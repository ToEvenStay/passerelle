//! Volume de chaque app.
//!
//! macOS n'a pas de mélangeur. Depuis macOS 14.4, on peut en revanche écouter le son
//! d'une app en coupant sa sortie d'origine : on le rejoue alors nous-mêmes, plus bas,
//! sur la même sortie. Une app laissée à 100 % n'est jamais touchée.

use crate::sky::{self, Grant};
use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::rc::{Allocated, Retained};
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_core_audio::*;
use objc2_core_audio_types::{AudioBufferList, AudioTimeStamp};
use objc2_core_foundation::{CFDictionary, CFRetained, CFString};
use objc2_foundation::{NSArray, NSBundle, NSMutableDictionary, NSNumber, NSObject, NSString, NSUUID};
use std::collections::{BTreeMap, HashMap};
use std::ffi::c_void;
use std::ptr::{NonNull, null};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

unsafe extern "C" {
    fn AudioHardwareCreateProcessTap(description: *const AnyObject, tap: *mut AudioObjectID) -> i32;
    fn AudioHardwareDestroyProcessTap(tap: AudioObjectID) -> i32;
}

/// `CATapMutedWhenTapped` : le son d'origine revient dès que l'écoute s'arrête.
const MUTED_WHEN_TAPPED: isize = 2;

/// App qui peut jouer du son.
#[derive(Clone, Debug, PartialEq)]
pub struct App {
    pub id: String,
    pub name: String,
    pub path: String,
    pub playing: bool,
    objects: Vec<AudioObjectID>,
}

fn address(selector: u32, scope: u32) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress {
        mSelector: selector,
        mScope: scope,
        mElement: kAudioObjectPropertyElementMain,
    }
}

const SYSTEM: AudioObjectID = kAudioObjectSystemObject as AudioObjectID;
const GLOBAL: u32 = kAudioObjectPropertyScopeGlobal;

fn read<T: Copy + Default>(object: AudioObjectID, selector: u32) -> Option<T> {
    let (mut value, mut size) = (T::default(), size_of::<T>() as u32);
    let address = address(selector, GLOBAL);
    // SAFETY: `size` annonce la taille exacte de `value`.
    let status = unsafe {
        AudioObjectGetPropertyData(
            object,
            NonNull::from(&address),
            0,
            null(),
            NonNull::from(&mut size),
            NonNull::from(&mut value).cast(),
        )
    };
    (status == 0).then_some(value)
}

fn read_list(object: AudioObjectID, selector: u32, scope: u32) -> Vec<AudioObjectID> {
    let address = address(selector, scope);
    let mut size = 0u32;
    // SAFETY: on alloue la taille annoncée, puis on garde ce qui a été écrit.
    unsafe {
        let place = NonNull::from(&address);
        if AudioObjectGetPropertyDataSize(object, place, 0, null(), NonNull::from(&mut size)) != 0 {
            return Vec::new();
        }
        let mut list = vec![0; size as usize / 4];
        let Some(out) = NonNull::new(list.as_mut_ptr()) else { return Vec::new() };
        if size == 0
            || AudioObjectGetPropertyData(object, place, 0, null(), NonNull::from(&mut size), out.cast()) != 0
        {
            return Vec::new();
        }
        list.truncate(size as usize / 4);
        list
    }
}

fn read_text(object: AudioObjectID, selector: u32) -> Option<String> {
    let raw = read::<usize>(object, selector)? as *mut CFString;
    // SAFETY: pour ces propriétés, macOS rend une chaîne qui nous appartient.
    NonNull::new(raw).map(|s| unsafe { CFRetained::from_raw(s) }.to_string())
}

/// Dossier de l'app la plus englobante : Chrome, et non son assistant audio.
fn outermost_app(path: &str) -> Option<&str> {
    path.find(".app/").map(|end| &path[..end + 4])
}

fn executable(pid: i32) -> Option<String> {
    let mut buffer = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: la taille annoncée est celle du tampon.
    let length = unsafe { libc::proc_pidpath(pid, buffer.as_mut_ptr().cast(), buffer.len() as u32) };
    (length > 0).then(|| String::from_utf8_lossy(&buffer[..length as usize]).into_owned())
}

/// Nom et identifiant d'une app d'après son dossier.
fn identity(path: &str) -> Option<(String, String)> {
    static KNOWN: Mutex<BTreeMap<String, (String, String)>> = Mutex::new(BTreeMap::new());
    let mut known = KNOWN.lock().ok()?;
    if let Some(found) = known.get(path) {
        return Some(found.clone());
    }
    let id = NSBundle::bundleWithPath(&NSString::from_str(path))?.bundleIdentifier()?.to_string();
    let name = objc2_foundation::NSFileManager::defaultManager().displayNameAtPath(&NSString::from_str(path));
    let name = name.to_string();
    let found = (id, name.trim_end_matches(".app").to_string());
    known.insert(path.to_string(), found.clone());
    Some(found)
}

/// Apps connues du système audio, regroupées avec leurs processus auxiliaires.
fn apps() -> Vec<App> {
    let mut found: BTreeMap<String, App> = BTreeMap::new();
    let own = std::process::id() as i32;
    for object in read_list(SYSTEM, kAudioHardwarePropertyProcessObjectList, GLOBAL) {
        let Some(pid) = read::<i32>(object, kAudioProcessPropertyPID) else { continue };
        if pid == own {
            continue;
        }
        let Some(path) = executable(pid) else { continue };
        let path = match outermost_app(&path) {
            Some(app) => app.to_string(),
            None => match executable(sky::responsible(pid)) {
                Some(path) if outermost_app(&path).is_some() => {
                    outermost_app(&path).unwrap_or_default().to_string()
                }
                _ => continue,
            },
        };
        let playing = read::<u32>(object, kAudioProcessPropertyIsRunningOutput) == Some(1);
        let Some((id, name)) = identity(&path) else { continue };
        let app = found.entry(id.clone()).or_insert(App { id, name, path, playing: false, objects: vec![] });
        app.playing |= playing;
        app.objects.push(object);
    }
    let mut apps: Vec<App> = found.into_values().collect();
    for app in &mut apps {
        app.objects.sort_unstable();
    }
    apps.sort_by_key(|a| a.name.to_lowercase());
    apps
}

/// Gain partagé avec le fil audio, qui ne doit jamais attendre.
struct Gain {
    wanted: AtomicU32,
    /// Dernier gain appliqué : on y va en douceur pour éviter les clics.
    applied: AtomicU32,
}

/// Écoute d'une app et relecture à son nouveau volume.
struct Channel {
    objects: Vec<AudioObjectID>,
    output: String,
    gain: Arc<Gain>,
    tap: AudioObjectID,
    device: AudioObjectID,
    procedure: AudioDeviceIOProcID,
}

// SAFETY: les identifiants sont de simples nombres et l'adresse d'une fonction.
unsafe impl Send for Channel {}

impl Channel {
    fn open(objects: &[AudioObjectID], output: &str, volume: f32) -> Result<Self, i32> {
        let gain = Arc::new(Gain {
            wanted: AtomicU32::new(volume.to_bits()),
            applied: AtomicU32::new(volume.to_bits()),
        });
        let mut channel = Self {
            objects: objects.to_vec(),
            output: output.to_string(),
            gain,
            tap: 0,
            device: 0,
            procedure: None,
        };
        // En cas d'échec, `Drop` défait ce qui a été ouvert et l'app retrouve son son normal.
        channel.connect().map(|()| channel)
    }

    fn connect(&mut self) -> Result<(), i32> {
        let check = |status: i32| if status == 0 { Ok(()) } else { Err(status) };
        let numbers: Vec<_> = self.objects.iter().map(|o| NSNumber::new_u32(*o)).collect();
        let uuid = NSUUID::new();
        // SAFETY: sélecteurs de CATapDescription, présents depuis macOS 14.2.
        unsafe {
            let blank: Allocated<NSObject> = msg_send![class!(CATapDescription), alloc];
            let tap: Retained<NSObject> =
                msg_send![blank, initStereoMixdownOfProcesses: &*NSArray::from_retained_slice(&numbers)];
            let _: () = msg_send![&tap, setUUID: &*uuid];
            let _: () = msg_send![&tap, setPrivate: true];
            let _: () = msg_send![&tap, setMuteBehavior: MUTED_WHEN_TAPPED];
            let _: () = msg_send![&tap, setName: &*NSString::from_str("Passerelle")];
            check(AudioHardwareCreateProcessTap(Retained::as_ptr(&tap).cast(), &mut self.tap))?;
        }
        let description = aggregate(&self.output, &uuid.UUIDString().to_string());
        // SAFETY: NSDictionary et CFDictionary sont le même objet ; les pointeurs sont valides.
        unsafe {
            let description = &*Retained::as_ptr(&description).cast::<CFDictionary>();
            check(AudioHardwareCreateAggregateDevice(description, NonNull::from(&mut self.device)))?;
            let data = Arc::as_ptr(&self.gain).cast_mut().cast();
            check(AudioDeviceCreateIOProcID(
                self.device,
                Some(play),
                data,
                NonNull::from(&mut self.procedure),
            ))?;
            self.close_microphones();
            check(AudioDeviceStart(self.device, self.procedure))
        }
    }

    /// Un casque a aussi un micro, que l'ouverture de la sortie réveillerait : le son d'un
    /// casque Bluetooth deviendrait celui d'un téléphone. On n'écoute que l'app.
    fn close_microphones(&self) {
        let inputs =
            read_list(self.device, kAudioDevicePropertyStreams, kAudioObjectPropertyScopeInput).len();
        let Some(procedure) = self.procedure.filter(|_| inputs > 1) else { return };
        // AudioHardwareIOProcStreamUsage : un pointeur, un nombre, puis un entier par flux.
        let mut usage = vec![0u32; 3 + inputs];
        usage[..2].copy_from_slice(&split(procedure as usize));
        usage[2] = inputs as u32;
        usage[2 + inputs] = 1;
        let mut whole = vec![0u64; usage.len().div_ceil(2)];
        let address = address(kAudioDevicePropertyIOProcStreamUsage, kAudioObjectPropertyScopeInput);
        // SAFETY: `whole` est aligné et assez grand pour la structure recopiée.
        unsafe {
            std::ptr::copy_nonoverlapping(usage.as_ptr(), whole.as_mut_ptr().cast::<u32>(), usage.len());
            AudioObjectSetPropertyData(
                self.device,
                NonNull::from(&address),
                0,
                null(),
                (usage.len() * 4) as u32,
                NonNull::new_unchecked(whole.as_mut_ptr().cast()),
            );
        }
    }
}

fn split(pointer: usize) -> [u32; 2] {
    let bytes = pointer.to_ne_bytes();
    [
        u32::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
        u32::from_ne_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
    ]
}

impl Drop for Channel {
    fn drop(&mut self) {
        // SAFETY: on ferme dans l'ordre inverse de l'ouverture. Une fois la procédure
        // détruite, le fil audio ne lit plus `gain`.
        unsafe {
            if self.procedure.is_some() {
                AudioDeviceStop(self.device, self.procedure);
                AudioDeviceDestroyIOProcID(self.device, self.procedure);
            }
            if self.device != 0 {
                AudioHardwareDestroyAggregateDevice(self.device);
            }
            if self.tap != 0 {
                AudioHardwareDestroyProcessTap(self.tap);
            }
        }
    }
}

/// Appareil virtuel, invisible des autres apps : la vraie sortie, plus l'écoute de l'app.
fn aggregate(output: &str, tap: &str) -> Retained<NSMutableDictionary<NSString, AnyObject>> {
    fn entry(dictionary: &NSMutableDictionary<NSString, AnyObject>, key: &str, value: &AnyObject) {
        dictionary.insert(&*NSString::from_str(key), value);
    }
    let yes = NSNumber::new_bool(true);
    let no = NSNumber::new_bool(false);
    let output = NSString::from_str(output);

    let real = NSMutableDictionary::new();
    entry(&real, "uid", &output);
    let heard = NSMutableDictionary::new();
    entry(&heard, "uid", &NSString::from_str(tap));
    entry(&heard, "drift", &yes);

    let whole = NSMutableDictionary::new();
    entry(&whole, "name", &NSString::from_str("Passerelle"));
    entry(&whole, "uid", &NSUUID::new().UUIDString());
    entry(&whole, "master", &output);
    entry(&whole, "private", &yes);
    entry(&whole, "stacked", &no);
    entry(&whole, "tapautostart", &yes);
    entry(&whole, "subdevices", &NSArray::from_retained_slice(&[real]));
    entry(&whole, "taps", &NSArray::from_retained_slice(&[heard]));
    whole
}

/// Fil audio : ni verrou, ni allocation.
unsafe extern "C-unwind" fn play(
    _: AudioObjectID,
    _: NonNull<AudioTimeStamp>,
    input: NonNull<AudioBufferList>,
    _: NonNull<AudioTimeStamp>,
    output: NonNull<AudioBufferList>,
    _: NonNull<AudioTimeStamp>,
    data: *mut c_void,
) -> i32 {
    // SAFETY: `data` pointe vers le `Gain` du canal, vivant tant que la procédure existe.
    // Core Audio fournit des tampons de flottants valides pour la durée de l'appel.
    unsafe {
        let gain = &*data.cast::<Gain>();
        let from = f32::from_bits(gain.applied.load(Relaxed));
        let to = f32::from_bits(gain.wanted.load(Relaxed));
        // L'écoute de l'app est toujours le dernier flux, après d'éventuels micros.
        let source = buffers(input.as_ptr())
            .last()
            .map(|b| (b.mData.cast::<f32>(), b.mNumberChannels as usize, b.mDataByteSize));
        let mut first = 0;
        for buffer in buffers(output.as_ptr()) {
            let channels = buffer.mNumberChannels as usize;
            if buffer.mData.is_null() || channels == 0 {
                continue;
            }
            let samples =
                std::slice::from_raw_parts_mut(buffer.mData.cast::<f32>(), buffer.mDataByteSize as usize / 4);
            match source {
                Some((data, inputs, bytes)) if !data.is_null() && inputs > 0 => {
                    let heard = std::slice::from_raw_parts(data, bytes as usize / 4);
                    mix(heard, inputs, samples, channels, first, from, to);
                }
                _ => samples.fill(0.0),
            }
            first += channels;
        }
        gain.applied.store(to.to_bits(), Relaxed);
    }
    0
}

unsafe fn buffers<'a>(list: *mut AudioBufferList) -> &'a [objc2_core_audio_types::AudioBuffer] {
    // SAFETY: la liste se prolonge au-delà de son premier élément, d'où le passage par l'adresse.
    unsafe {
        std::slice::from_raw_parts((&raw const (*list).mBuffers).cast(), (*list).mNumberBuffers as usize)
    }
}

/// Recopie le son vers les canaux `first..` de la sortie, en glissant d'un gain à l'autre.
fn mix(heard: &[f32], inputs: usize, out: &mut [f32], channels: usize, first: usize, from: f32, to: f32) {
    let frames = out.len() / channels;
    let step = (to - from) / frames.max(1) as f32;
    for (index, frame) in out.chunks_exact_mut(channels).enumerate() {
        let gain = from + step * index as f32;
        let Some(source) = heard.get(index * inputs..(index + 1) * inputs) else {
            frame.fill(0.0);
            continue;
        };
        for (channel, sample) in frame.iter_mut().enumerate() {
            // Au-delà de la stéréo, les autres haut-parleurs se taisent.
            *sample = source.get(first + channel).map_or(0.0, |s| s * gain);
        }
    }
}

/// Uid de la sortie choisie dans macOS.
fn output() -> Option<String> {
    let device = read::<AudioObjectID>(SYSTEM, kAudioHardwarePropertyDefaultOutputDevice)?;
    read_text(device, kAudioDevicePropertyDeviceUID)
}

/// Volume général de la sortie, tel que le règle macOS (`kAudioHardwareServiceDeviceProperty_VirtualMainVolume`).
const MAIN_VOLUME: u32 = u32::from_be_bytes(*b"vmvc");

fn read_output<T: Copy + Default>(device: AudioObjectID, selector: u32) -> Option<T> {
    let (mut value, mut size) = (T::default(), size_of::<T>() as u32);
    let address = address(selector, kAudioObjectPropertyScopeOutput);
    // SAFETY: `size` annonce la taille exacte de `value`.
    let status = unsafe {
        AudioObjectGetPropertyData(
            device,
            NonNull::from(&address),
            0,
            null(),
            NonNull::from(&mut size),
            NonNull::from(&mut value).cast(),
        )
    };
    (status == 0).then_some(value)
}

fn write_output<T: Copy>(device: AudioObjectID, selector: u32, value: T) -> bool {
    let address = address(selector, kAudioObjectPropertyScopeOutput);
    let size = size_of::<T>() as u32;
    // SAFETY: `size` annonce la taille exacte de `value`.
    let status = unsafe {
        AudioObjectSetPropertyData(
            device,
            NonNull::from(&address),
            0,
            null(),
            size,
            NonNull::from(&value).cast(),
        )
    };
    status == 0
}

/// Change le volume du Mac, en points sur cent, et le montre.
pub fn nudge(points: i32) {
    static QUEUE: OnceLock<DispatchRetained<DispatchQueue>> = OnceLock::new();
    let queue = QUEUE.get_or_init(|| DispatchQueue::new("passerelle.volume", None));
    queue.exec_async(move || {
        let Some(device) = read::<AudioObjectID>(SYSTEM, kAudioHardwarePropertyDefaultOutputDevice) else {
            return;
        };
        // Certaines sorties, comme un écran HDMI, n'ont pas de volume réglable.
        let Some(now) = read_output::<f32>(device, MAIN_VOLUME) else { return };
        let percent = nudged(now, points);
        if !write_output(device, MAIN_VOLUME, percent as f32 / 100.0) {
            return;
        }
        if points > 0 && read_output::<u32>(device, kAudioDevicePropertyMute) == Some(1) {
            write_output(device, kAudioDevicePropertyMute, 0u32);
        }
        DispatchQueue::main().exec_async(move || crate::wheel::show(percent));
    });
}

fn nudged(now: f32, points: i32) -> i32 {
    ((now * 100.0).round() as i32 + points).clamp(0, 100)
}

/// Volumes voulus et écoutes en cours. Ne sert que sur la file audio.
#[derive(Default)]
struct Mixer {
    volumes: HashMap<String, f32>,
    channels: HashMap<String, Channel>,
    /// Processus dont on surveille les départs et arrêts de lecture.
    watched: Vec<AudioObjectID>,
    failed: Option<i32>,
    watching: bool,
}

static MIXER: OnceLock<Mutex<Mixer>> = OnceLock::new();
static APPS: Mutex<Vec<App>> = Mutex::new(Vec::new());

fn queue() -> &'static DispatchQueue {
    static QUEUE: OnceLock<DispatchRetained<DispatchQueue>> = OnceLock::new();
    QUEUE.get_or_init(|| DispatchQueue::new("com.toevenstay.passerelle.son", None))
}

fn mixer(work: impl FnOnce(&mut Mixer) + Send + 'static) {
    queue().exec_async(move || {
        if let Ok(mut mixer) = MIXER.get_or_init(Mutex::default).lock() {
            work(&mut mixer);
        }
    });
}

/// Apps vues au dernier passage.
pub fn list() -> Vec<App> {
    APPS.lock().map(|a| a.clone()).unwrap_or_default()
}

/// Reprend les volumes enregistrés et suit les changements.
pub fn start(volumes: HashMap<String, f32>) {
    mixer(|mixer| {
        mixer.volumes = volumes;
        if !mixer.watching {
            mixer.watching = true;
            watch(SYSTEM, kAudioHardwarePropertyProcessObjectList);
            watch(SYSTEM, kAudioHardwarePropertyDefaultOutputDevice);
        }
        mixer.update();
    });
}

/// Rend leur volume normal à toutes les apps.
pub fn stop() {
    mixer(|mixer| {
        mixer.volumes.clear();
        mixer.channels.clear();
    });
}

pub fn refresh() {
    mixer(Mixer::update);
}

/// Attend la fin des réglages en cours, pour les essais en ligne de commande.
pub fn wait() -> Option<i32> {
    let mut failed = None;
    queue().exec_sync(|| failed = MIXER.get().and_then(|m| m.lock().ok()?.failed));
    failed
}

pub fn set_volume(id: &str, volume: f32) {
    let id = id.to_string();
    mixer(move |mixer| {
        if let Some(channel) = mixer.channels.get(&id) {
            channel.gain.wanted.store(volume.to_bits(), Relaxed);
        }
        let known = mixer.volumes.insert(id.clone(), volume).is_some();
        // À 100 %, on garde l'écoute ouverte jusqu'au prochain passage : le curseur bouge peut-être encore.
        if !known || !mixer.channels.contains_key(&id) {
            mixer.update();
        }
    });
}

fn watch(object: AudioObjectID, selector: u32) {
    let address = address(selector, GLOBAL);
    let changed = RcBlock::new(|_: u32, _: NonNull<AudioObjectPropertyAddress>| refresh());
    // SAFETY: Core Audio copie le bloc et l'oublie quand l'objet disparaît.
    unsafe {
        AudioObjectAddPropertyListenerBlock(
            object,
            NonNull::from(&address),
            Some(queue()),
            RcBlock::as_ptr(&changed),
        );
    }
}

impl Mixer {
    fn update(&mut self) {
        let apps = apps();
        if let Ok(mut shown) = APPS.lock() {
            shown.clone_from(&apps);
        }
        self.volumes.retain(|_, volume| *volume < 0.999);
        // Sans autorisation, l'écoute ne donnerait que du silence.
        if sky::audio_grant() == Grant::No {
            self.channels.clear();
            return;
        }
        let Some(output) = output() else { return self.channels.clear() };
        for app in &apps {
            if !self.volumes.contains_key(&app.id) {
                continue;
            }
            for object in &app.objects {
                if !self.watched.contains(object) {
                    self.watched.push(*object);
                    watch(*object, kAudioProcessPropertyIsRunningOutput);
                }
            }
        }
        let present = read_list(SYSTEM, kAudioHardwarePropertyProcessObjectList, GLOBAL);
        self.watched.retain(|o| present.contains(o));

        // Une app muette n'est plus écoutée : sinon, le Mac croirait qu'elle joue et ne dormirait pas.
        let wanted = |channel: &Channel, id: &String| {
            apps.iter().any(|a| a.id == *id && a.playing && a.objects == channel.objects)
                && channel.output == output
        };
        let volumes = &self.volumes;
        self.channels.retain(|id, channel| volumes.contains_key(id) && wanted(channel, id));
        for app in apps.iter().filter(|a| a.playing) {
            let Some(volume) = self.volumes.get(&app.id) else { continue };
            if self.channels.contains_key(&app.id) {
                continue;
            }
            match Channel::open(&app.objects, &output, *volume) {
                Ok(channel) => {
                    self.failed = None;
                    self.channels.insert(app.id.clone(), channel);
                }
                Err(status) => self.failed = Some(status),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_app_behind_a_helper() {
        let helper = "/Applications/Google Chrome.app/Contents/Frameworks/X.app/Contents/MacOS/X";
        assert_eq!(outermost_app(helper), Some("/Applications/Google Chrome.app"));
        assert_eq!(outermost_app("/usr/bin/afplay"), None);
    }

    #[test]
    fn keeps_the_main_volume_in_range() {
        assert_eq!(nudged(0.22265625, 2), 24);
        assert_eq!(nudged(0.01, -8), 0);
        assert_eq!(nudged(0.99, 8), 100);
    }

    #[test]
    fn lowers_the_sound() {
        let mut out = [9.0; 4];
        mix(&[1.0, -1.0, 0.5, -0.5], 2, &mut out, 2, 0, 0.5, 0.5);
        assert_eq!(out, [0.5, -0.5, 0.25, -0.25]);
    }

    #[test]
    fn slides_from_one_volume_to_the_next() {
        let mut out = [0.0; 4];
        mix(&[1.0; 8], 2, &mut out, 1, 0, 0.0, 1.0);
        assert_eq!(out, [0.0, 0.25, 0.5, 0.75]);
    }

    #[test]
    fn keeps_extra_speakers_silent() {
        let mut out = [9.0; 4];
        mix(&[1.0, 1.0], 2, &mut out, 4, 0, 1.0, 1.0);
        assert_eq!(out, [1.0, 1.0, 0.0, 0.0]);
        mix(&[1.0, 1.0], 2, &mut out[..2], 2, 2, 1.0, 1.0);
        assert_eq!(out[..2], [0.0, 0.0]);
    }
}

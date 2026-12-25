//! Calcul des dates du calendrier, sans dépendre du fuseau ni de macOS.

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Day {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

impl Day {
    pub fn new(year: i32, month: u32, day: u32) -> Self {
        Self { year, month, day }
    }

    /// Jour courant, dans le fuseau du Mac.
    pub fn today() -> Self {
        // SAFETY: `localtime_r` remplit la structure que nous lui passons.
        unsafe {
            let now = libc::time(std::ptr::null_mut());
            let mut parts: libc::tm = std::mem::zeroed();
            libc::localtime_r(&now, &mut parts);
            Self::new(parts.tm_year + 1900, parts.tm_mon as u32 + 1, parts.tm_mday as u32)
        }
    }

    /// Nombre de jours depuis le 1er janvier 1970.
    pub fn number(self) -> i64 {
        let year = i64::from(self.year) - i64::from(self.month <= 2);
        let era = year.div_euclid(400);
        let of_era = year - era * 400;
        let month = (i64::from(self.month) + 9) % 12;
        let of_year = (153 * month + 2) / 5 + i64::from(self.day) - 1;
        era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
    }

    pub fn from_number(number: i64) -> Self {
        let shifted = number + 719_468;
        let era = shifted.div_euclid(146_097);
        let of_era = shifted - era * 146_097;
        let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
        let of_year = of_era - (365 * year + year / 4 - year / 100);
        let month = (5 * of_year + 2) / 153;
        let day = of_year - (153 * month + 2) / 5 + 1;
        let month = if month < 10 { month + 3 } else { month - 9 };
        Self::new((year + era * 400 + i64::from(month <= 2)) as i32, month as u32, day as u32)
    }

    pub fn plus(self, days: i64) -> Self {
        Self::from_number(self.number() + days)
    }

    /// 0 pour lundi, 6 pour dimanche.
    pub fn weekday(self) -> i64 {
        (self.number() + 3).rem_euclid(7)
    }

    /// Numéro de semaine en usage en Belgique (ISO) : la semaine 1 contient le premier jeudi.
    pub fn week(self) -> i64 {
        let thursday = self.plus(3 - self.weekday());
        (thursday.number() - Self::new(thursday.year, 1, 1).number()) / 7 + 1
    }

    /// Premier jour du mois situé `months` plus loin.
    pub fn month_start(self, months: i32) -> Self {
        let index = self.year * 12 + self.month as i32 - 1 + months;
        Self::new(index.div_euclid(12), index.rem_euclid(12) as u32 + 1, 1)
    }

    /// Lundi de la première ligne du mois affiché.
    pub fn grid_start(self) -> Self {
        let first = Self::new(self.year, self.month, 1);
        first.plus(-first.weekday())
    }

    /// Heure locale de minuit ce jour-là, en secondes depuis 1970.
    pub fn midnight(self) -> f64 {
        // SAFETY: `mktime` complète la structure ; -1 lui laisse choisir l'heure d'été.
        unsafe {
            let mut parts: libc::tm = std::mem::zeroed();
            parts.tm_year = self.year - 1900;
            parts.tm_mon = self.month as i32 - 1;
            parts.tm_mday = self.day as i32;
            parts.tm_isdst = -1;
            libc::mktime(&mut parts) as f64
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_go_both_ways() {
        assert_eq!(Day::new(1970, 1, 1).number(), 0);
        for number in (-200_000..200_000).step_by(17) {
            assert_eq!(Day::from_number(number).number(), number);
        }
    }

    #[test]
    fn weekdays() {
        assert_eq!(Day::new(2026, 12, 25).weekday(), 4);
        assert_eq!(Day::new(2024, 2, 29).weekday(), 3);
    }

    #[test]
    fn weeks_around_new_year() {
        assert_eq!(Day::new(2026, 12, 25).week(), 52);
        assert_eq!(Day::new(2027, 1, 1).week(), 53);
        assert_eq!(Day::new(2027, 1, 4).week(), 1);
        assert_eq!(Day::new(2024, 12, 30).week(), 1);
    }

    #[test]
    fn months_turn_the_year() {
        assert_eq!(Day::new(2026, 12, 25).month_start(1), Day::new(2027, 1, 1));
        assert_eq!(Day::new(2026, 1, 31).month_start(-1), Day::new(2025, 12, 1));
        assert_eq!(Day::new(2026, 12, 25).grid_start(), Day::new(2026, 11, 30));
        assert_eq!(Day::new(2028, 2, 28).plus(1), Day::new(2028, 2, 29));
    }
}

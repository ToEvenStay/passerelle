// Démo : une fausse barre des menus. Les menus et les icônes reviennent au survol,
// au clavier ou au toucher ; la note se coche à mesure qu'on essaie.
const english = document.documentElement.lang === "en";
const locale = english ? "en-GB" : "fr-FR";
const screen = document.querySelector(".screen");
const find = (selector) => screen.querySelector(selector);
const done = (step) => find(`[data-step="${step}"]`).classList.add("done");

function reveal(zone, step) {
	const button = zone.querySelector("button");
	const set = (open) => {
		zone.classList.toggle("open", open);
		button.setAttribute("aria-expanded", open);
		if (open) done(step);
	};
	zone.addEventListener("pointerenter", (event) => event.pointerType === "mouse" && set(true));
	zone.addEventListener("pointerleave", (event) => event.pointerType === "mouse" && set(false));
	button.addEventListener("click", (event) => {
		// La souris a déjà ouvert au survol.
		if (event.pointerType === "mouse") return;
		set(!zone.classList.contains("open"));
	});
	zone.addEventListener("focusout", () => set(false));
}
reveal(find(".app"), "menus");
reveal(find(".fold"), "icons");

for (const slot of screen.querySelectorAll(".slot")) reveal(slot, "windows");

const tabs = [find(".mix"), find(".day"), find(".servers")];
for (const tab of tabs) {
	tab.addEventListener("click", () => {
		const open = tab.getAttribute("aria-expanded") !== "true";
		for (const other of tabs) {
			const shown = other === tab && open;
			other.setAttribute("aria-expanded", shown);
			document.getElementById(other.getAttribute("aria-controls")).hidden = !shown;
		}
		if (tab === tabs[1] && open) done("calendar");
	});
}

for (const range of screen.querySelectorAll(".panel input")) {
	const show = () => {
		range.style.setProperty("--part", `${range.value}%`);
		range.parentElement.querySelector("output").textContent = english ? `${range.value}%` : `${range.value} %`;
	};
	show();
	range.addEventListener("input", () => {
		show();
		done("sound");
	});
}

const today = new Date();
let shown = new Date(today.getFullYear(), today.getMonth(), 1);
find(".day text").textContent = today.getDate();
const clock = () => {
	find(".clock").textContent = new Date().toLocaleTimeString(locale, { hour: "2-digit", minute: "2-digit" });
};
clock();
setInterval(clock, 5000);

function month() {
	find(".month b").textContent = shown.toLocaleDateString(locale, { month: "long", year: "numeric" });
	const first = new Date(shown);
	first.setDate(1 - ((shown.getDay() + 6) % 7));
	const cells = [];
	for (let i = 0; i < 7; i++) {
		const day = new Date(first.getFullYear(), first.getMonth(), first.getDate() + i);
		cells.push(`<span class="head">${day.toLocaleDateString(locale, { weekday: "narrow" })}</span>`);
	}
	for (let i = 0; i < 42; i++) {
		const day = new Date(first.getFullYear(), first.getMonth(), first.getDate() + i);
		const kind = day.toDateString() === today.toDateString() ? "today" : day.getMonth() === shown.getMonth() ? "" : "out";
		cells.push(`<span class="${kind}">${day.getDate()}</span>`);
	}
	find(".days").innerHTML = cells.join("");
}
month();
for (const button of screen.querySelectorAll("[data-month]")) {
	button.addEventListener("click", () => {
		shown = new Date(shown.getFullYear(), shown.getMonth() + Number(button.dataset.month), 1);
		month();
	});
}

const copy = document.querySelector(".copy");
copy.addEventListener("click", async () => {
	const label = copy.textContent;
	const pre = document.getElementById("command");
	try {
		await navigator.clipboard.writeText(pre.textContent);
		copy.textContent = copy.dataset.done;
		setTimeout(() => (copy.textContent = label), 1800);
	} catch {
		getSelection().selectAllChildren(pre);
	}
});

// Un serveur arrêté quitte la liste, et le compteur suit.
for (const button of screen.querySelectorAll("#servers button")) {
	button.addEventListener("click", () => {
		button.closest("li").remove();
		find(".count").textContent = screen.querySelectorAll("#servers li").length || "";
	});
}

const toggle = find(".toggle");
toggle.addEventListener("click", () => {
	const playing = toggle.getAttribute("aria-pressed") !== "true";
	toggle.setAttribute("aria-pressed", playing);
	toggle.querySelector("use").setAttribute("href", playing ? "#pause" : "#play");
});

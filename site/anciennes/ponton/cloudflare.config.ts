import { defineConfig } from "cf/config";

// L'ancienne adresse de ponton : elle renvoie tout vers la page de Timonerie.
export default defineConfig({
	worker: {
		name: "ponton",
		compatibilityDate: "2026-12-16",
		domains: ["ponton.toevenstay.com"],
		// Seulement sur ce domaine : ni adresse workers.dev, ni aperçus.
		workersDev: false,
		previewUrls: false,
	},
});

import { defineConfig } from "cf/config";

// L'ancienne adresse de lucarne : elle renvoie tout vers la page de Timonerie.
export default defineConfig({
	worker: {
		name: "lucarne",
		compatibilityDate: "2026-12-16",
		domains: ["lucarne.toevenstay.com"],
		// Seulement sur ce domaine : ni adresse workers.dev, ni aperçus.
		workersDev: false,
		previewUrls: false,
	},
});

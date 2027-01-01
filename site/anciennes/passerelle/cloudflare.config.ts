import { defineConfig } from "cf/config";

// L'ancienne adresse de passerelle : elle renvoie tout vers la page de Timonerie.
export default defineConfig({
	worker: {
		name: "passerelle",
		compatibilityDate: "2026-12-16",
		domains: ["passerelle.toevenstay.com"],
		// Seulement sur ce domaine : ni adresse workers.dev, ni aperçus.
		workersDev: false,
		previewUrls: false,
	},
});

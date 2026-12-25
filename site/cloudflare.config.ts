import { defineConfig } from "cf/config";

// Page de Passerelle : des fichiers statiques, aucun code serveur.
export default defineConfig({
	worker: {
		name: "passerelle",
		compatibilityDate: "2026-12-16",
		assets: { notFoundHandling: "404-page" },
		domains: ["passerelle.toevenstay.com"],
	},
});

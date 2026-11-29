// Entry of the Koda FX Setup UI (built by `vite.setup.config.js`, served by `tools/setup`).
import "$lib/ui/tokens.css";
import "$lib/ui/base.css";
import { mount } from "svelte";
import { setAppearance } from "$lib/ui";
import Setup from "./Setup.svelte";

// The setup wears the brand colours: the icon's orange on the default cream theme.
setAppearance({ theme: "retro-cream", accent: "orange" });

const target = document.getElementById("setup");
if (target) mount(Setup, { target });

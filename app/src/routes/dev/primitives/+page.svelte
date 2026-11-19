<script lang="ts">
  // Developer-only gallery: every primitive in every state. Labels here are plain
  // English on purpose; real screens localise through t("key").
  import { onMount } from "svelte";
  import "$lib/ui/tokens.css";
  import "$lib/ui/base.css";
  import "./gallery.css";
  import { applyAppearance } from "$lib/ui/theme.svelte";
  import SectionButtons from "./SectionButtons.svelte";
  import SectionIcons from "./SectionIcons.svelte";
  import SectionInputs from "./SectionInputs.svelte";
  import SectionOverlays from "./SectionOverlays.svelte";
  import SectionShortcuts from "./SectionShortcuts.svelte";
  import SectionSurfaces from "./SectionSurfaces.svelte";
  import Toolbar from "./Toolbar.svelte";

  onMount(applyAppearance);
</script>

<svelte:head>
  <title>Primitives</title>
</svelte:head>

<div class="g-page">
  <Toolbar />
  <main class="g-content">
    <SectionButtons />
    <SectionInputs />
    <SectionShortcuts />
    <SectionOverlays />
    <SectionSurfaces />
    <SectionIcons />
  </main>
</div>

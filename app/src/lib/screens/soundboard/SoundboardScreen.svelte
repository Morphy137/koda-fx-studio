<script lang="ts">
  // Standalone design mock. It deliberately does not invoke a backend or retain file data.
  import { createSoundboardMock, type MockSound, type SoundChanges } from "$lib/audio/soundboard-mock";
  import { t } from "$lib/i18n/index.svelte";
  import PageHeader from "$lib/shell/PageHeader.svelte";
  import { Panel } from "$lib/ui";

  const board = createSoundboardMock();
  let sounds = $state<MockSound[]>([]);
  let playing = $state<string[]>([]);
  let error = $state("");

  function refresh() {
    sounds = board.sounds();
    playing = board.playing();
  }

  function addFiles(files: FileList | File[]) {
    let rejected = false;
    for (const file of Array.from(files)) {
      try { board.add(file.name); } catch { rejected = true; }
    }
    error = rejected ? "soundboard.unsupported" : "";
    refresh();
  }

  function update(id: string, changes: SoundChanges) {
    try {
      board.update(id, changes);
      error = "";
    } catch {
      error = "soundboard.invalid_settings";
    }
    refresh();
  }

  function toggle(id: string) {
    if (playing.includes(id)) board.stop(id);
    else board.trigger(id);
    refresh();
  }

  function remove(id: string) {
    board.remove(id);
    refresh();
  }
</script>

<div class="soundboard">
  <PageHeader title={t("nav.soundboard")} icon="pads" hue="purple" />
  <Panel padding="md">
    <p class="notice">{t("soundboard.mock_notice")}</p>
    <div class="drop" role="group" aria-label={t("soundboard.drop_hint")} ondragover={(event) => event.preventDefault()} ondrop={(event) => { event.preventDefault(); if (event.dataTransfer) addFiles(event.dataTransfer.files); }}>
      <label class="import">
        {t("soundboard.import")}
        <input type="file" accept=".wav,.mp3,.ogg,.flac" multiple onchange={(event) => { if (event.currentTarget.files) addFiles(event.currentTarget.files); event.currentTarget.value = ""; }} />
      </label>
      <span>{t("soundboard.drop_hint")}</span>
    </div>
    {#if error}<p class="error" role="alert">{t(error)}</p>{/if}
  </Panel>
  {#if sounds.length === 0}
    <p>{t("soundboard.empty")}</p>
  {:else}
    <ul class="grid" role="list">
      {#each sounds as sound (sound.id)}
        <li>
          <Panel padding="md">
            <div class="card">
              <h2 title={sound.name}>{sound.name}</h2>
              <button type="button" onclick={() => toggle(sound.id)} aria-pressed={playing.includes(sound.id)}>
                {t(playing.includes(sound.id) ? "soundboard.mock_stop" : "soundboard.mock_trigger")}
              </button>
              <label>{t("soundboard.volume")}
                <input type="range" min="0" max="1" step="0.01" value={sound.volume} oninput={(event) => update(sound.id, { volume: Number(event.currentTarget.value) })} />
                <span>{Math.round(sound.volume * 100)}%</span>
              </label>
              <div class="trim">
                <label>{t("soundboard.start_seconds")}
                  <input type="number" min="0" step="0.01" value={sound.start} onchange={(event) => update(sound.id, { start: event.currentTarget.valueAsNumber })} />
                </label>
                <label>{t("soundboard.end_seconds")}
                  <input type="number" min="0" step="0.01" value={sound.end ?? ""} onchange={(event) => update(sound.id, { end: event.currentTarget.value === "" ? null : event.currentTarget.valueAsNumber })} />
                </label>
              </div>
              <label class="check"><input type="checkbox" checked={sound.loop} onchange={(event) => update(sound.id, { loop: event.currentTarget.checked })} />{t("soundboard.loop")}</label>
              <label>{t("soundboard.shortcut")}
                <input type="text" value={sound.shortcut} maxlength="64" onchange={(event) => update(sound.id, { shortcut: event.currentTarget.value })} />
              </label>
              <button type="button" onclick={() => remove(sound.id)}>{t("soundboard.remove")}</button>
            </div>
          </Panel>
        </li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  .soundboard, .card { display: grid; gap: var(--s-4); }
  .notice { margin: 0 0 var(--s-3); }
  .drop { display: flex; align-items: center; flex-wrap: wrap; gap: var(--s-3); border: 1px dashed currentColor; border-radius: var(--r-md); padding: var(--s-4); }
  .import { cursor: pointer; text-decoration: underline; }
  .import input { max-width: 100%; }
  .error { color: var(--color-danger, #b22); }
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(240px, 1fr)); gap: var(--s-4); list-style: none; margin: 0; padding: 0; }
  .card h2 { margin: 0; overflow-wrap: anywhere; }
  .card label { display: grid; gap: var(--s-2); }
  .card label.check { display: flex; align-items: center; }
  .trim { display: grid; grid-template-columns: 1fr 1fr; gap: var(--s-2); }
  .trim input { width: 100%; min-width: 0; }
</style>

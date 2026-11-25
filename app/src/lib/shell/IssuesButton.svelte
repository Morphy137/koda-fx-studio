<script lang="ts">
  // The title bar's single problem alert. It is absent while everything is fine; otherwise it
  // shows how many problems are active (coloured by the worst one) and opens a menu that lists
  // them and jumps to the screen where each is fixed. It also hosts the polite live region that
  // announces engine state changes to assistive technology.
  import { goto } from "$app/navigation";
  import { engine, engineStateLabel, soundboard } from "$lib/audio";
  import { errorLabel } from "$lib/audio/labels";
  import { streamSafe } from "$lib/audio/stream-safe.svelte";
  import { t } from "$lib/i18n/index.svelte";
  import { firstRun } from "$lib/setup/first-run.svelte";
  import { confirmDialog } from "$lib/ui";
  import { Button, Menu, type MenuItem } from "$lib/ui";
  import { collectIssues, worstSeverity, type Issue, type IssueFix } from "./issues.js";
  import { tip } from "./tip";

  const issues = $derived(
    collectIssues({
      engineLoaded: engine.loaded,
      engineState: engine.engineState,
      engineRecovering: engine.recovery !== null,
      findings: streamSafe.snapshot?.findings,
      soundboardError: soundboard.loadError ? errorLabel(soundboard.loadError) : null,
      feedback: {
        risk: engine.monitorOutputRisk,
        detected: engine.feedback?.detected ?? false,
        ducked: engine.feedback?.ducked ?? false,
      },
      setup: firstRun.issueSource,
    }),
  );
  const severity = $derived(worstSeverity(issues));
  const label = $derived(t(issues.length === 1 ? "titlebar.issues_one" : "titlebar.issues_other", { count: issues.length }));
  const hint = $derived(t("titlebar.issues_hint"));
  const announcement = $derived(t("titlebar.engine", { state: engineStateLabel(engine.engineState ?? "stopped") }));

  let open = $state(false);
  let trigger: HTMLButtonElement | undefined = $state();

  function reasonOf(issue: Issue): string | undefined {
    if (issue.detail) return issue.detail;
    return issue.reasonKey ? t(issue.reasonKey, issue.params) : undefined;
  }

  // The fix that runs for an issue's one-click action, then clears any live warning.
  function runFix(fix: IssueFix): void {
    if (fix.id === "monitor_off") void engine.fixFeedbackByTurningMonitorOff();
    else if (fix.id === "monitor_lower") void engine.fixFeedbackByLoweringMonitor();
    else if (fix.id === "restart_now") void restartWindows();
    else void firstRun.dismissCableReminder();
  }

  async function restartWindows(): Promise<void> {
    const confirmed = await confirmDialog({
      title: t("setup.cable.restart_confirm_title"),
      message: t("setup.cable.restart_confirm_body"),
      confirmLabel: t("setup.cable.restart_confirm"),
      cancelLabel: t("setup.cancel"),
    });
    if (confirmed) await firstRun.restartWindows();
  }

  const FIX_ICONS = { monitor_off: "headphones", monitor_lower: "volume", restart_now: "refresh", dismiss_cable_reminder: "close" } as const;

  const items = $derived<MenuItem[]>(
    issues.flatMap((issue) => [
      {
        id: issue.id,
        label: t(issue.titleKey),
        description: reasonOf(issue),
        icon: issue.severity === "danger" ? "error" : issue.severity === "info" ? "info" : "warning",
        danger: issue.severity === "danger",
        onselect: () => (issue.run === "open_setup" ? firstRun.openWizard() : void goto(issue.href)),
      } satisfies MenuItem,
      ...(issue.fixes ?? []).map(
        (fix) =>
          ({
            id: `${issue.id}:${fix.id}`,
            label: t(fix.labelKey),
            icon: FIX_ICONS[fix.id],
            onselect: () => runFix(fix),
          }) satisfies MenuItem,
      ),
    ]),
  );

  // The menu goes away with the last problem.
  $effect(() => {
    if (issues.length === 0) open = false;
  });
</script>

<span class="sr-only" role="status" aria-live="polite">{announcement}</span>

{#if severity}
  <span class="slot">
    <Button
      bind:ref={trigger}
      class="issues-btn"
      size="sm"
      hue={severity}
      icon={severity === "danger" ? "error" : severity === "info" ? "info" : "warning"}
      aria-haspopup="menu"
      aria-expanded={open}
      aria-label={`${label}. ${hint}`}
      onclick={() => (open = !open)}
      {@attach tip({ text: hint })}
    >
      {label}
    </Button>
    <Menu bind:open anchor={trigger ?? null} {items} label={label} placement="bottom-end" />
  </span>
{/if}

<style>
  /* Same shape and type as the mute button and the stream mode button: one control language in
     the bar. The wrapper adds the specificity needed to override Button's own scoped rules. */
  .slot {
    display: inline-flex;
    align-items: center;
    animation: issues-in var(--dur-3) var(--ease-spring);
  }

  .slot :global(.issues-btn) {
    --height: var(--titlebar-pill-height);
    --lift: var(--lift-1);
    height: var(--titlebar-pill-height);
    gap: var(--s-1);
    padding: 0 var(--s-2);
    font-size: var(--fs-sm);
  }

  .slot :global(.issues-btn svg) {
    width: 14px;
    height: 14px;
  }

  @keyframes issues-in {
    from {
      opacity: 0;
      transform: translateX(8px) scale(0.9);
    }
  }
</style>

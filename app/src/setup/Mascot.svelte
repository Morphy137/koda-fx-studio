<script lang="ts" module>
  export type Mood = "happy" | "busy" | "party" | "sad" | "wave";
</script>

<script lang="ts">
  // Koda, the app icon come to life: the FX knob with eyes. Its mood follows the screen.

  interface Props {
    mood?: Mood;
    size?: number;
  }

  let { mood = "happy", size = 168 }: Props = $props();
</script>

<div class="mascot" data-mood={mood} style:--size="{size}px" aria-hidden="true">
  <svg viewBox="0 0 256 256" width={size} height={size}>
    <!-- The depth layer moves with the face, so every tilt keeps the same 3D edge. -->
    <g class="body">
      <!-- Same geometry as icons/source.svg, drawn on its 128 px grid. -->
      <g transform="scale(2)">
        <rect class="shadow" x="10" y="18" width="108" height="102" rx="28" />
        <rect class="face" x="10" y="10" width="108" height="102" rx="28" />
        <path d="M40 86A34 34 0 1 1 88 86" class="track" />
        <path d="M40 86A34 34 0 0 1 81 32.6" class="level" />
        <circle cx="64" cy="62" r="23" class="knob-side" />
        <circle cx="64" cy="60" r="19" class="knob-top" />
        <path d="M64 53l4.5-8" class="pointer" />
        <path d="M52 100h4M60 96v8M64 94v12M68 96v8M72 100h4" class="wave" />
      </g>
      <g class="eyes">
        {#if mood === "party" || mood === "wave"}
          <path d="M109 119 q7 -9 14 0" class="eye-arc" />
          <path d="M133 119 q7 -9 14 0" class="eye-arc" />
        {:else if mood === "sad"}
          <path d="M107 112 l14 -5" class="eye-arc" />
          <path d="M149 112 l-14 -5" class="eye-arc" />
          <circle cx="116" cy="121" r="5" class="eye" />
          <circle cx="140" cy="121" r="5" class="eye" />
        {:else}
          <ellipse cx="116" cy="117" rx="5" ry="7" class="eye blink" />
          <ellipse cx="140" cy="117" rx="5" ry="7" class="eye blink" />
        {/if}
      </g>
      <ellipse cx="111" cy="135" rx="5" ry="3" class="cheek" />
      <ellipse cx="145" cy="135" rx="5" ry="3" class="cheek" />
    </g>
  </svg>
  {#if mood === "party"}
    <span class="confetti c1"></span>
    <span class="confetti c2"></span>
    <span class="confetti c3"></span>
    <span class="confetti c4"></span>
    <span class="confetti c5"></span>
    <span class="confetti c6"></span>
  {/if}
  {#if mood === "busy"}
    <span class="note n1">♪</span>
    <span class="note n2">♫</span>
  {/if}
</div>

<style>
  .mascot {
    position: relative;
    width: var(--size);
    height: var(--size);
  }

  svg {
    overflow: visible;
  }

  /* The icon keeps its own colours in every theme. */
  .shadow {
    fill: #d9c49c;
  }

  .face {
    fill: #f7ebd3;
  }

  .track,
  .level,
  .pointer,
  .wave {
    fill: none;
    stroke-linecap: round;
  }

  .track {
    stroke: #e6d5b3;
    stroke-width: 7;
  }

  .level {
    stroke: #d9670f;
    stroke-width: 7;
  }

  .knob-side {
    fill: #2e3d55;
  }

  .knob-top {
    fill: #1d2a3d;
  }

  .pointer {
    stroke: #f7ebd3;
    stroke-width: 5;
  }

  .wave {
    stroke: #d9670f;
    stroke-width: 3;
  }

  /* The face sits on the knob. */
  .eye {
    fill: #f7ebd3;
  }

  .eye-arc {
    fill: none;
    stroke: #f7ebd3;
    stroke-width: 4;
    stroke-linecap: round;
  }

  .cheek {
    fill: #ff8fab;
    opacity: 0.8;
  }

  .body {
    transform-origin: 128px 230px;
    transform-box: view-box;
  }

  .blink {
    transform-box: fill-box;
    transform-origin: center;
    animation: blink 4.2s infinite;
  }

  [data-mood="happy"] .body {
    animation: bob 2.4s var(--ease-in-out) infinite alternate;
  }

  [data-mood="wave"] .body {
    animation: wobble 1.4s var(--ease-in-out) infinite alternate;
  }

  [data-mood="busy"] .body {
    animation: hop 0.6s var(--ease-in-out) infinite alternate;
  }

  [data-mood="party"] .body {
    animation: party 0.5s var(--ease-in-out) 4 alternate, bob 2.4s 2s var(--ease-in-out) infinite alternate;
  }

  [data-mood="sad"] .body {
    transform: rotate(-4deg) translateY(4px);
  }

  .confetti {
    position: absolute;
    top: 30%;
    left: 50%;
    width: 10px;
    height: 16px;
    border-radius: 3px;
    opacity: 0;
    animation: confetti 1.6s var(--ease-out) forwards;
  }

  .c1 { background: var(--yellow); --dx: -120px; --dy: -90px; --r: 200deg; }
  .c2 { background: var(--blue); --dx: 110px; --dy: -110px; --r: -160deg; animation-delay: 0.1s; }
  .c3 { background: var(--green); --dx: -90px; --dy: 40px; --r: 120deg; animation-delay: 0.2s; }
  .c4 { background: var(--purple); --dx: 120px; --dy: 30px; --r: -220deg; animation-delay: 0.05s; }
  .c5 { background: var(--orange); --dx: -30px; --dy: -140px; --r: 300deg; animation-delay: 0.15s; }
  .c6 { background: var(--yellow); --dx: 50px; --dy: -150px; --r: -90deg; animation-delay: 0.25s; }

  .note {
    position: absolute;
    top: 0;
    font-size: 28px;
    font-weight: 700;
    color: var(--on-accent);
    opacity: 0;
    animation: note 1.6s var(--ease-out) infinite;
  }

  .n1 { left: 4%; }
  .n2 { right: 4%; animation-delay: 0.8s; }

  @keyframes blink {
    0%, 92%, 100% { transform: scaleY(1); }
    95% { transform: scaleY(0.1); }
  }

  @keyframes bob {
    from { transform: translateY(0) rotate(-2deg); }
    to { transform: translateY(-8px) rotate(2deg); }
  }

  @keyframes wobble {
    from { transform: rotate(-6deg); }
    to { transform: rotate(6deg); }
  }

  @keyframes hop {
    from { transform: translateY(0) scale(1, 1); }
    to { transform: translateY(-10px) scale(0.98, 1.02); }
  }

  @keyframes party {
    from { transform: scale(1) rotate(0); }
    to { transform: scale(1.08) rotate(-5deg); }
  }

  @keyframes confetti {
    0% { opacity: 1; transform: translate(0, 0) rotate(0); }
    100% { opacity: 0; transform: translate(var(--dx), var(--dy)) rotate(var(--r)); }
  }

  @keyframes note {
    0% { opacity: 0; transform: translateY(20px); }
    30% { opacity: 1; }
    100% { opacity: 0; transform: translateY(-30px); }
  }

  @media (prefers-reduced-motion: reduce) {
    .body, .blink, .note, .confetti {
      animation: none !important;
    }
  }
</style>

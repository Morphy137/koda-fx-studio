<script lang="ts" module>
  export type Mood = "happy" | "busy" | "party" | "sad" | "wave";
</script>

<script lang="ts">
  // Koda, the app icon come to life: the microphone slab with eyes. Its mood follows the screen.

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
      <rect class="shadow" x="20" y="36" width="216" height="206" rx="56" />
      <rect class="face" x="20" y="20" width="216" height="206" rx="56" />
      <g transform="translate(38 28) scale(7.5)" class="mic">
        <path d="M12 3a3 3 0 0 0-3 3v5a3 3 0 0 0 6 0V6a3 3 0 0 0-3-3z" class="capsule" />
        <path d="M6 11a6 6 0 0 0 12 0M12 17v4M9 21h6" class="stand" />
      </g>
      <g class="eyes">
        {#if mood === "party" || mood === "wave"}
          <path d="M110 84 q7 -9 14 0" class="eye-arc" />
          <path d="M132 84 q7 -9 14 0" class="eye-arc" />
        {:else if mood === "sad"}
          <path d="M108 79 l14 -5" class="eye-arc" />
          <path d="M148 79 l-14 -5" class="eye-arc" />
          <circle cx="117" cy="86" r="5" class="eye" />
          <circle cx="139" cy="86" r="5" class="eye" />
        {:else}
          <ellipse cx="117" cy="82" rx="5" ry="7" class="eye blink" />
          <ellipse cx="139" cy="82" rx="5" ry="7" class="eye blink" />
        {/if}
      </g>
      <ellipse cx="112" cy="100" rx="5" ry="3" class="cheek" />
      <ellipse cx="144" cy="100" rx="5" ry="3" class="cheek" />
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

  .shadow {
    fill: #b61f43;
  }

  .face {
    fill: #f0325f;
  }

  .capsule {
    fill: #fff;
    stroke: #fff;
    stroke-width: 1.5;
    stroke-linejoin: round;
  }

  .stand {
    fill: none;
    stroke: #fff;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  /* The face sits on the white capsule. */
  .eye {
    fill: #1d2a3d;
  }

  .eye-arc {
    fill: none;
    stroke: #1d2a3d;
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

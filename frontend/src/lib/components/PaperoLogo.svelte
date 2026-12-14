<script lang="ts">
  interface Props {
    size?: number;
    class?: string;
  }

  let { size = 24, class: className = '' }: Props = $props();
</script>

<!-- Adaptive Linear Origami Papero micro-logo (Proposta D) -->
<svg
  class={`papero-logo ${className}`}
  viewBox="0 0 32 32"
  width={size}
  height={size}
  fill="none"
  aria-hidden="true"
>
  <g transform="translate(16 16) scale(1.1) translate(-16 -16)" stroke-linecap="round" stroke-linejoin="round">
    <!-- Outer origami silhouette -->
    <polygon
      class="pl-body"
      points="14.1,6.2 19.4,7.0 20.6,10.8 18.0,13.0 20.8,14.8 23.6,20.0 21.4,24.3 15.3,25.4 8.8,24.0 5.5,18.9 6.5,12.6 10.9,16.4 15.1,16.8 12.7,11.4 13.1,8.4"
      stroke-width="1.5"
    />
    <!-- Internal origami fold creases -->
    <path
      class="pl-crease"
      d="M13.1,8.4 L16.9,9.8 L19.4,7.0 M16.9,9.8 L17.5,13.0 L15.1,16.8 L20.5,20.8 L15.3,25.4"
      stroke-width="1.05"
    />
    <!-- Folded origami wing -->
    <polygon
      class="pl-wing"
      points="6.8,18.6 13.8,17.6 14.9,21.3 11.2,23.5"
      stroke-width="1.15"
    />
    <!-- Amber/gold folded beak signature -->
    <polygon class="pl-beak-top" points="20.1,10.3 26.8,12.0 21.0,12.5" />
    <polygon class="pl-beak-bot" points="18.0,13.0 21.0,12.5 26.8,12.0 23.8,13.6" />
  </g>
</svg>

<style>
  .papero-logo {
    display: inline-block;
    flex-shrink: 0;
  }
  .pl-body,
  .pl-wing {
    fill: var(--logo-fill);
    stroke: var(--logo-stroke);
  }
  .pl-crease {
    fill: none;
    stroke: var(--logo-crease);
  }
  .pl-beak-top {
    fill: var(--logo-beak-top);
  }
  .pl-beak-bot {
    fill: var(--logo-beak-bot);
  }
</style>

<script lang="ts">
  import { untrack } from 'svelte';
  import { appearance, DEFAULT_PRIMARY } from '../appearance.svelte';
  import { animateMark, markSvg } from '../brandMark';

  let { size = 20 }: { size?: number } = $props();
  const id = $props.id();
  const primary = $derived(appearance.primary ?? DEFAULT_PRIMARY);
  const markup = markSvg(untrack(() => primary), 256, id);
</script>

{#if appearance.icon}
  <img class="mark" src={appearance.icon} width={size} height={size} alt="" />
{:else}
  <span class="mark" aria-hidden="true" style:width="{size}px" style:height="{size}px" use:animateMark={primary}>{@html markup}</span>
{/if}

<style>
  .mark {
    display: block;
    flex: none;
  }
  .mark :global(svg) {
    width: 100%;
    height: 100%;
    display: block;
  }
  img.mark {
    border-radius: 30%;
    object-fit: cover;
  }
</style>

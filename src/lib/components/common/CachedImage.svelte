<script lang="ts">
  import { Music } from "lucide-svelte";

  let {
    src = null,
    alt = "",
    rounded = "rounded-md",
    className = "w-full h-full",
  }: {
    src?: string | null;
    alt?: string;
    rounded?: string;
    className?: string;
  } = $props();

  let failed = $state(false);
  let loaded = $state(false);
  $effect(() => {
    src;
    failed = false;
    loaded = false;
  });
</script>

<div class="relative overflow-hidden bg-white/[0.06] shrink-0 flex items-center justify-center {rounded} {className}">
  {#if src && !failed}
    <img
      {src}
      {alt}
      loading="lazy"
      decoding="async"
      class="w-full h-full object-cover transition-opacity duration-200 {loaded ? 'opacity-100' : 'opacity-0'}"
      onload={() => (loaded = true)}
      onerror={() => (failed = true)}
    />
  {:else}
    <Music class="w-1/3 h-1/3 text-white/35" />
  {/if}
</div>

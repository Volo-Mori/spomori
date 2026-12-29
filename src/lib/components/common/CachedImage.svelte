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
  $effect(() => {
    src;
    failed = false;
  });
</script>

<div class="relative overflow-hidden bg-[#282828] shrink-0 flex items-center justify-center {rounded} {className}">
  {#if src && !failed}
    <img
      {src}
      {alt}
      decoding="async"
      referrerpolicy="no-referrer"
      class="w-full h-full object-cover"
      onerror={() => (failed = true)}
    />
  {:else}
    <Music class="w-1/3 h-1/3 text-white/35" />
  {/if}
</div>

<script lang="ts">
  import { Music } from "lucide-svelte";

  let {
    src = null,
    videoId = null,
    alt = "",
    rounded = "rounded-[4px]",
    className = "w-12 h-12",
  }: {
    src?: string | null;
    videoId?: string | null;
    alt?: string;
    rounded?: string;
    className?: string;
  } = $props();

  let stage = $state<0 | 1 | 2>(0);
  let activeUrl = $derived.by(() => {
    if (stage === 0 && src && src.trim().length > 0) return src.trim();
    if (stage <= 1 && videoId && videoId.trim().length > 0) {
      return `https://i.ytimg.com/vi/${videoId.trim()}/hqdefault.jpg`;
    }
    return null;
  });

  $effect(() => {
    src;
    videoId;
    stage = 0;
  });

  function onError() {
    if (stage === 0 && videoId && videoId.trim().length > 0) {
      stage = 1;
    } else {
      stage = 2;
    }
  }
</script>

<div class="relative overflow-hidden bg-[#282828] shrink-0 flex items-center justify-center {rounded} {className}">
  {#if activeUrl && stage < 2}
    <img
      src={activeUrl}
      {alt}
      decoding="async"
      referrerpolicy="no-referrer"
      class="w-full h-full object-cover block"
      onerror={onError}
    />
  {:else}
    <Music class="w-[38%] h-[38%] text-white/35" />
  {/if}
</div>

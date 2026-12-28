<script lang="ts">
  import { navigate } from "../../stores/router.svelte";
  import type { ShelfItem } from "../../types";
  import CachedImage from "../common/CachedImage.svelte";

  let { title, items }: { title: string; items: ShelfItem[] } = $props();

  function openItem(item: ShelfItem) {
    if (item.kind === "playlist") navigate({ view: "playlist", uri: item.uri });
    else if (item.kind === "album") navigate({ view: "album", uri: item.uri });
    else if (item.kind === "artist") navigate({ view: "artist", uri: item.uri });
  }
</script>

<section class="mb-7">
  <h2 class="text-xl font-bold text-white mb-3 tracking-tight">{title}</h2>
  <div class="shelf-scroll flex gap-4 overflow-x-auto pb-2">
    {#each items as item (item.uri)}
      <button
        onclick={() => openItem(item)}
        class="group w-[172px] shrink-0 p-3 rounded-lg bg-[#181818] hover:bg-[#242424] transition-colors text-left cursor-pointer"
      >
        <CachedImage
          src={item.artworkUrl}
          alt={item.title}
          rounded={item.kind === "artist" ? "rounded-full" : "rounded-md"}
          className="w-full aspect-square mb-3 shadow-lg"
        />
        <div class="text-sm font-semibold text-white truncate">{item.title}</div>
        <div class="text-xs text-[#a7a7a7] truncate mt-1">{item.subtitle}</div>
      </button>
    {/each}
  </div>
</section>

<style>
  .shelf-scroll {
    scrollbar-width: none;
    -ms-overflow-style: none;
  }
  .shelf-scroll::-webkit-scrollbar {
    display: none;
  }
</style>

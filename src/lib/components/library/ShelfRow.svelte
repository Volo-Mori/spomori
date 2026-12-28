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

<section class="mb-6 md:mb-7">
  <h2 class="px-4 md:px-0 text-[21px] md:text-xl font-bold text-white mb-3 tracking-tight">{title}</h2>
  <div class="no-scrollbar flex gap-3.5 md:gap-4 overflow-x-auto px-4 md:px-0 pb-1 md:pb-2">
    {#each items as item (item.uri)}
      <button
        onclick={() => openItem(item)}
        class="group w-[148px] md:w-[172px] shrink-0 p-0 md:p-3 rounded-lg bg-transparent md:bg-[#181818] md:hover:bg-[#242424] transition-colors text-left cursor-pointer"
      >
        <CachedImage
          src={item.artworkUrl}
          alt={item.title}
          rounded={item.kind === "artist" ? "rounded-full" : "rounded-[6px] md:rounded-md"}
          className="w-full aspect-square mb-2 md:mb-3 shadow-lg"
        />
        <div class="text-[13px] md:text-sm font-medium md:font-semibold text-white line-clamp-2 md:truncate leading-tight">{item.title}</div>
        <div class="text-[12px] md:text-xs text-[#b3b3b3] md:text-[#a7a7a7] truncate mt-0.5 md:mt-1">{item.subtitle}</div>
      </button>
    {/each}
  </div>
</section>

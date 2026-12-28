<script lang="ts">
  import { X, Keyboard } from "lucide-svelte";

  let { open = false, onclose }: { open: boolean; onclose: () => void } = $props();

  const shortcuts = [
    ["Space", "Play / Pause"],
    ["F", "Toggle Fullscreen Cinema Mode"],
    ["Ctrl + K", "Quick Jump search"],
    ["Ctrl + B", "Timestamp Bookmarks"],
    ["Alt + Shift + M", "Toggle Floating Mini-Player"],
    ["M", "Mute / Unmute"],
    ["← / →", "Seek backward / forward 5s"],
    ["?", "Show keyboard shortcuts"],
    ["Esc", "Close active modal / Cinema Mode"],
  ];
</script>

{#if open}
  <div class="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4" role="dialog" aria-label="Keyboard Shortcuts">
    <div class="w-full max-w-sm rounded-2xl bg-[#16161a] p-5 text-white shadow-2xl ring-1 ring-white/10">
      <div class="flex items-center justify-between mb-4">
        <div class="flex items-center gap-2 text-sm font-semibold">
          <Keyboard size={16} class="text-[#1DB954]" /> Keyboard Shortcuts
        </div>
        <button class="text-white/50 hover:text-white cursor-pointer" onclick={onclose} aria-label="Close">
          <X size={16} />
        </button>
      </div>
      <div class="space-y-2 text-xs">
        {#each shortcuts as [key, desc]}
          <div class="flex items-center justify-between py-1 border-b border-white/[0.06] last:border-0">
            <span class="text-white/75">{desc}</span>
            <kbd class="rounded bg-white/10 px-2 py-0.5 font-mono text-[11px] font-semibold text-white">{key}</kbd>
          </div>
        {/each}
      </div>
    </div>
  </div>
{/if}

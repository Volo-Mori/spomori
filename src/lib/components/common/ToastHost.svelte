<script lang="ts">
  import { ui } from "../../stores/ui.svelte";
  import { AlertTriangle, Info, XCircle } from "lucide-svelte";
</script>

<div
  class="toast-host fixed right-4 left-4 md:left-auto md:right-5 md:bottom-24 z-[70] flex flex-col items-center md:items-end gap-2 pointer-events-none"
>
  {#each ui.toasts as t (t.id)}
    <div
      class="pointer-events-auto flex items-center gap-2.5 px-4 py-2.5 rounded-lg text-sm font-medium shadow-2xl border max-w-sm
        {t.level === 'error'
        ? 'bg-[#2a1215] border-red-500/40 text-red-100'
        : t.level === 'warn'
          ? 'bg-[#262011] border-amber-400/40 text-amber-100'
          : 'bg-[#202020] border-white/10 text-white'}"
    >
      {#if t.level === "error"}
        <XCircle class="w-4 h-4 text-red-400 shrink-0" />
      {:else if t.level === "warn"}
        <AlertTriangle class="w-4 h-4 text-amber-400 shrink-0" />
      {:else}
        <Info class="w-4 h-4 text-[#1db954] shrink-0" />
      {/if}
      <span class="truncate flex-1">{t.message}</span>
      {#if t.action}
        <button
          type="button"
          onclick={() => {
            const fn = t.action!.onClick;
            ui.toasts = ui.toasts.filter((x) => x.id !== t.id);
            fn();
          }}
          class="px-2.5 py-1 rounded-full bg-[#1db954] text-black text-xs font-bold shrink-0 cursor-pointer"
        >{t.action.label}</button>
      {/if}
    </div>
  {/each}
</div>

<style>
  @media (max-width: 767px) {
    .toast-host {
      top: calc(64px + max(env(safe-area-inset-top), var(--safe-top, 0px)));
      bottom: auto;
    }
  }
</style>

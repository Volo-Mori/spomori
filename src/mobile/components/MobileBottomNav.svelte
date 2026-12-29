<script lang="ts">
  import { BarChart3, Home, Search } from "lucide-svelte";
  import type { Route } from "../../lib/types";

  let { route, onnav }: { route: Route; onnav: (r: Route) => void } = $props();
  let inLib = $derived(
    route.view === "library" ||
      route.view === "liked" ||
      route.view === "downloads" ||
      route.view === "history" ||
      route.view === "playlist" ||
      route.view === "album" ||
      route.view === "artist"
  );
</script>

<nav
  class="flex items-center justify-around px-2 pt-2 bg-transparent"
  style="padding-bottom: max(0.5rem, env(safe-area-inset-bottom), var(--safe-bottom, 0px));"
  aria-label="Primary navigation"
>
  <button
    onclick={() => onnav({ view: "home" })}
    class="flex min-h-[46px] min-w-[60px] flex-col items-center justify-center gap-1 text-[11px] font-medium cursor-pointer active:scale-95 transition-transform {route.view === 'home' ? 'text-white' : 'text-[#b3b3b3]'}"
  >
    <Home class="w-[22px] h-[22px] {route.view === 'home' ? 'stroke-[2.4]' : 'stroke-[1.9]'}" />
    <span>Home</span>
  </button>

  <button
    onclick={() => onnav({ view: "search" })}
    class="flex min-h-[46px] min-w-[60px] flex-col items-center justify-center gap-1 text-[11px] font-medium cursor-pointer active:scale-95 transition-transform {route.view === 'search' ? 'text-white' : 'text-[#b3b3b3]'}"
  >
    <Search class="w-[22px] h-[22px] {route.view === 'search' ? 'stroke-[2.4]' : 'stroke-[1.9]'}" />
    <span>Search</span>
  </button>

  <button
    onclick={() => onnav({ view: "library" })}
    class="flex min-h-[46px] min-w-[60px] flex-col items-center justify-center gap-1 text-[11px] font-medium cursor-pointer active:scale-95 transition-transform {inLib ? 'text-white' : 'text-[#b3b3b3]'}"
  >
    <svg class="w-[22px] h-[22px]" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width={inLib ? "2.4" : "1.9"} stroke-linecap="round">
      <line x1="4" y1="5" x2="4" y2="19" />
      <line x1="10" y1="5" x2="10" y2="19" />
      <line x1="15" y1="5.5" x2="20" y2="19" />
    </svg>
    <span>Your Library</span>
  </button>

  <button
    onclick={() => onnav({ view: "wrapped" })}
    class="flex min-h-[46px] min-w-[60px] flex-col items-center justify-center gap-1 text-[11px] font-medium cursor-pointer active:scale-95 transition-transform {route.view === 'wrapped' ? 'text-white' : 'text-[#b3b3b3]'}"
  >
    <BarChart3 class="w-[22px] h-[22px] {route.view === 'wrapped' ? 'stroke-[2.4]' : 'stroke-[1.9]'}" />
    <span>Wrapped</span>
  </button>
</nav>

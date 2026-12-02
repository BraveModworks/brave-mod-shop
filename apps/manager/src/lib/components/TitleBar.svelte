<script lang="ts">
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import { app } from '$lib/app.svelte';
  import { tr } from '$lib/i18n.svelte';
  import { Search } from '@lucide/svelte';
  import symbol from '../../assets/symbol-256.png';

  const win = () => getCurrentWindow();
</script>

<header data-tauri-drag-region class="flex h-10 shrink-0 items-center gap-3 border-b border-line bg-sunken pl-3 select-none">
  <img src={symbol} alt="" class="pointer-events-none size-5" />
  <span data-tauri-drag-region class="text-[13px] font-semibold">Brave<span class="text-accent-text">Mod</span>works</span>
  <div data-tauri-drag-region class="flex flex-1 justify-center">
    <button onclick={() => (app.paletteOpen = true)} class="flex h-7 w-full max-w-md items-center gap-2 rounded-sm border border-line-2 bg-bg px-2 text-left text-[13px] text-text-3 hover:border-text-3">
      <Search class="size-3.5" aria-hidden="true" />
      <span class="min-w-0 flex-1 truncate" title={tr('window.search')}>{tr('window.search')}</span>
      <kbd class="mono rounded-xs border border-line-2 px-1 text-[11px]">Ctrl K</kbd>
    </button>
  </div>
  <div class="flex h-full">
    <button aria-label={tr('window.minimize')} onclick={() => win().minimize()} class="grid w-[46px] place-items-center text-text-2 transition-colors duration-[var(--dur-fast)] hover:bg-hover hover:text-text">
      <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true"><path d="M0 5.5h10" stroke="currentColor" /></svg>
    </button>
    <button aria-label={tr('window.maximize')} onclick={() => win().toggleMaximize()} class="grid w-[46px] place-items-center text-text-2 transition-colors duration-[var(--dur-fast)] hover:bg-hover hover:text-text">
      <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true"><rect x=".5" y=".5" width="9" height="9" rx="1.5" fill="none" stroke="currentColor" /></svg>
    </button>
    <button aria-label={tr('window.close')} onclick={() => win().close()} class="grid w-[46px] place-items-center text-text-2 transition-colors duration-[var(--dur-fast)] hover:bg-[#C42B1C] hover:text-white">
      <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true"><path d="M.5.5l9 9M9.5.5l-9 9" stroke="currentColor" /></svg>
    </button>
  </div>
</header>

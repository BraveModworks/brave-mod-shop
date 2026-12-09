<script lang="ts">
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import { inTauri } from '$lib/api';
  import { app } from '$lib/app.svelte';
  import { tr } from '$lib/i18n.svelte';
  import { Search } from '@lucide/svelte';
  import symbol from '../../assets/symbol-256.png';

  const desktop = inTauri();
  const win = () => (desktop ? getCurrentWindow() : null);
  const fitsWorkArea = () =>
    typeof window !== 'undefined' &&
    window.outerWidth >= window.screen.availWidth - 2 &&
    window.outerHeight >= window.screen.availHeight - 2;
  let maximized = $state(fitsWorkArea());

  function toggleMaximize() {
    const w = win();
    if (!w) return;
    maximized = !maximized;
    void w.toggleMaximize();
  }
</script>

<svelte:window onresize={() => (maximized = fitsWorkArea())} />

<header data-tauri-drag-region class="flex h-10 shrink-0 items-center gap-3 border-b border-line bg-sunken pl-3 select-none">
  <img src={symbol} alt="" class="pointer-events-none size-5" />
  <span data-tauri-drag-region class="text-[13px] font-semibold">Brave<span class="text-accent-text">Mod</span>works</span>
  <div data-tauri-drag-region class="flex flex-1 justify-center">
    <button onclick={() => (app.paletteOpen = true)} class="flex h-7 w-full max-w-md items-center gap-2 rounded-sm border border-line-2 bg-bg px-2 text-left text-[13px] text-text-3 transition-colors duration-[var(--dur-fast)] hover:border-text-3 hover:bg-raised">
      <Search class="size-3.5 shrink-0" aria-hidden="true" />
      <span class="min-w-0 flex-1 truncate" title={tr('window.search')}>{tr('window.search')}</span>
      <kbd class="mono shrink-0 rounded-xs border border-line-2 px-1 text-[11px]">Ctrl K</kbd>
    </button>
  </div>
  <div class="flex h-full">
    <button aria-label={tr('window.minimize')} onclick={() => void win()?.minimize()} class="grid w-[46px] place-items-center text-text-2 transition-colors duration-[var(--dur-fast)] hover:bg-hover hover:text-text">
      <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true"><path d="M0 5.5h10" stroke="currentColor" /></svg>
    </button>
    <button aria-label={tr('window.maximize')} onclick={toggleMaximize} class="grid w-[46px] place-items-center text-text-2 transition-colors duration-[var(--dur-fast)] hover:bg-hover hover:text-text">
      {#if maximized}
        <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
          <rect x="0.5" y="2.5" width="7" height="7" rx="1" fill="none" stroke="currentColor" />
          <path d="M2.5 2.5V1.5a1 1 0 0 1 1-1h5a1 1 0 0 1 1 1v5a1 1 0 0 1-1 1H7.5" fill="none" stroke="currentColor" />
        </svg>
      {:else}
        <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true"><rect x=".5" y=".5" width="9" height="9" rx="1.5" fill="none" stroke="currentColor" /></svg>
      {/if}
    </button>
    <button aria-label={tr('window.close')} onclick={() => void win()?.close()} class="grid w-[46px] place-items-center text-text-2 transition-colors duration-[var(--dur-fast)] hover:bg-[#C42B1C] hover:text-white">
      <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true"><path d="M.5.5l9 9M9.5.5l-9 9" stroke="currentColor" /></svg>
    </button>
  </div>
</header>

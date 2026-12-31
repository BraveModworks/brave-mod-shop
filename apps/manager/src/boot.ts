// The window's outline, drawn while the app itself is still loading. It has no
// text or controls of its own, and the app replaces it in one step.
const bar = (width: string, height = 'h-2.5') => `<span class="block ${height} rounded-full bg-active" style="width:${width}"></span>`;

export function drawShell(target: HTMLElement, collapsed: boolean) {
  const nav = ['62%', '54%', '58%'].map((width) =>
    `<div class="flex h-8 items-center ${collapsed ? 'justify-center' : 'gap-2.5 px-2'}"><span class="size-4 shrink-0 rounded-xs bg-active"></span>${collapsed ? '' : bar(width)}</div>`).join('');
  const card = `<div class="flex gap-3.5 rounded-lg border border-line bg-raised p-4"><span class="size-11 shrink-0 rounded-lg bg-active"></span><div class="flex flex-1 flex-col gap-2.5 pt-1">${bar('45%')}${bar('85%')}${bar('60%')}</div></div>`;
  target.innerHTML = `<div data-boot aria-hidden="true" class="flex h-full flex-col">
    <div data-tauri-drag-region class="h-10 shrink-0 border-b border-line bg-sunken"></div>
    <div class="flex min-h-0 flex-1">
      <div class="flex shrink-0 flex-col gap-0.5 border-r border-line bg-sunken p-2 ${collapsed ? 'w-[52px]' : 'w-[216px]'}">${nav}</div>
      <div class="boot-content min-w-0 flex-1 overflow-hidden"><div class="mx-auto flex max-w-[1180px] flex-col gap-5 p-6">
        <div class="flex flex-col gap-2.5 pt-1.5 pb-2">${bar('120px', 'h-4')}${bar('260px')}</div>
        <div class="grid grid-cols-[repeat(auto-fill,minmax(330px,1fr))] gap-3">${card.repeat(6)}</div>
      </div></div>
    </div>
  </div>`;
}

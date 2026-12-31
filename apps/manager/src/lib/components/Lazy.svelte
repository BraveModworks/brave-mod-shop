<script lang="ts" module>
  import type { Component } from 'svelte';
  // One promise per view, so a view that was loaded once appears without a gap.
  const views = new Map<unknown, Promise<unknown>>();
  export type Load<P extends Record<string, any>> = () => Promise<{ default: Component<P> }>;
  export function once<P extends Record<string, any>>(load: Load<P>): Promise<{ default: Component<P> }> {
    let view = views.get(load) as Promise<{ default: Component<P> }> | undefined;
    if (!view) {
      view = load();
      views.set(load, view);
      view.catch(() => views.delete(load));
    }
    return view;
  }
</script>

<script lang="ts" generics="P extends Record<string, any>">
  let { load, props }: { load: Load<P>; props: P } = $props();
  const view = $derived(once(load));
</script>

{#await view then { default: View }}<View {...props} />{/await}

<script lang="ts">
  import { RefreshCw } from '@lucide/svelte';
  import { app } from '$lib/app.svelte';
  import { Button } from '$lib/components/ui/button';
  import { tr, type Message } from '$lib/i18n.svelte';
  import { marketplaceError, marketplaceStatus } from '$lib/marketplace';

  let busy = $state(false);
  let result = $state<Message | null>(null);

  async function check() {
    busy = true;
    result = null;
    try {
      const { distributionAdvertised } = await marketplaceStatus();
      result = distributionAdvertised ? 'marketplace.distributionAdvertised' : 'marketplace.distributionOff';
    } catch (reason) {
      result = marketplaceError(reason);
    } finally {
      busy = false;
    }
  }
</script>

<div class="mx-auto flex max-w-[900px] flex-col gap-5 p-6">
  <header class="flex flex-wrap items-start justify-between gap-3">
    <div>
      <h1 class="text-[20px] leading-7 font-semibold tracking-[-0.015em]">{tr('nav.updates')}</h1>
      <p class="text-text-2">{tr('marketplace.signedUpdatesRequired')}</p>
    </div>
    <Button variant="outline" onclick={check} disabled={busy}>
      <RefreshCw class="size-4" aria-hidden="true" />{tr('marketplace.checkStatus')}
    </Button>
  </header>
  <section class="rounded-lg border border-line bg-raised p-4" aria-labelledby="marketplace-update-heading">
    <h2 id="marketplace-update-heading" class="font-semibold">{tr('marketplace.serviceStatus')}</h2>
    <p role="status" class="mt-1 text-text-2">
      {tr(busy ? 'settings.checking' : (result ?? 'marketplace.statusUnchecked'))}
    </p>
    <Button class="mt-3" size="sm" variant="outline" onclick={() => app.go({ name: 'discover' })}>
      {tr('installed.browse')}
    </Button>
  </section>
</div>

<script lang="ts">
	import ControlPanel from '$lib/components/layout/shell/ControlPanel.svelte';
	import OrgPluginActivity from '$lib/components/org/OrgPluginActivity.svelte';
	import { orgStore } from '$lib/org/orgStore.svelte';
</script>

<ControlPanel crumbs={[{ label: 'Plugin activity' }]} />

<div class="flex min-h-0 w-full flex-1 flex-col gap-4 px-4 py-4 md:px-6">
	<!-- The current organization's; a switch of organization starts the page afresh. -->
	{#key orgStore.current}
		{#if orgStore.current}
			<div class="flex min-h-0 min-w-0 flex-1 flex-col">
				<OrgPluginActivity db={orgStore.current} />
			</div>
		{:else}
			<p class="text-sm text-muted-foreground">Loading organization…</p>
		{/if}
	{/key}
</div>

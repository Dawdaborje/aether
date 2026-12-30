<script lang="ts">
	import ControlPanel from '$lib/components/layout/shell/ControlPanel.svelte';
	import RequestsPanel from '$lib/components/requests/RequestsPanel.svelte';
</script>

<ControlPanel crumbs={[{ label: 'Requests' }]} />

<div class="flex w-full flex-1 flex-col gap-4 px-4 py-4 md:px-6">
	<RequestsPanel />
</div>

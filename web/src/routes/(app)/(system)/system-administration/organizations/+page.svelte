<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { tabName } from '$lib/components/layout/pageTrail.svelte';
	import LoadFailed from '$lib/components/errors/LoadFailed.svelte';
	import { errorMessage } from '$lib/errors/report';
	import { fetchOrganizations } from '$lib/org/api';
	import { useQueryClient } from '@tanstack/svelte-query';

	// An installation has one organization, so there is no list to show: go to it.
	let failed = $state<string | null>(null);
	const client = useQueryClient();
	tabName(() => (failed ? 'Organization' : null));

	async function open() {
		failed = null;
		try {
			const [only] = await client.fetchQuery({
				queryKey: ['organizations'],
				queryFn: fetchOrganizations
			});
			if (only) {
				await goto(resolve(`/system-administration/organizations/${only.db_name}/overview`), { replaceState: true });
			} else {
				failed = 'This installation has no organization yet. Run `aether --init`.';
			}
		} catch (error) {
			failed = errorMessage(error, 'The organization could not be loaded.');
		}
	}

	onMount(open);
</script>

{#if failed}
	<LoadFailed message={failed} onRetry={open} retrying={false} />
{/if}

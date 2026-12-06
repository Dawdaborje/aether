<script lang="ts">
	import { DetailSkeleton } from '$lib/components/ui/skeleton';
	import { reportError } from '$lib/errors/report';
	import { page } from '$app/state';
	import { settingsCrumbs } from '$lib/components/layout/crumbs';
	import ControlPanel from '$lib/components/layout/shell/ControlPanel.svelte';
	import SettingsNav from '$lib/components/settings/SettingsNav.svelte';
	import { fetchSettingsCatalog, type CatalogGroup } from '$lib/settings/api';
	import { setContext } from 'svelte';
	import { createQuery, useQueryClient } from '@tanstack/svelte-query';

	let { children } = $props();

	// General always comes first; the rest keep the order the server gave.
	const isGeneral = (group: CatalogGroup) =>
		group.slug === 'general' || /^general( settings)?$/i.test(group.label);
	const generalFirst = (list: CatalogGroup[]) =>
		[...list].sort((a, b) => Number(isGeneral(b)) - Number(isGeneral(a)));

	const client = useQueryClient();
	const catalogQuery = createQuery(() => ({
		queryKey: ['settings', 'catalog'],
		queryFn: fetchSettingsCatalog,
		retry: 1
	}));
	const groups = $derived<CatalogGroup[]>(generalFirst(catalogQuery.data?.groups ?? []));
	const loading = $derived(catalogQuery.isPending && !catalogQuery.isError);
	let error = $state('');
	$effect(() => {
		if (catalogQuery.error) error = reportError(catalogQuery.error, 'Failed to load settings');
	});

	setContext('settings-groups', {
		get groups() {
			return groups;
		},
		setGroups(next: CatalogGroup[]) {
			client.setQueryData(['settings', 'catalog'], (old: typeof catalogQuery.data) =>
				old ? { ...old, groups: next } : old
			);
		}
	});
</script>

<ControlPanel crumbs={settingsCrumbs(page.url.pathname, groups)} />
<div class="w-full space-y-4 px-4 py-4 md:px-6">
	<div class="grid gap-6 md:grid-cols-[12rem_minmax(0,1fr)]">
		<SettingsNav {groups} />
		<div class="min-w-0">
			{#if loading}
				<DetailSkeleton fields={6} label="Loading settings…" />
			{:else if error}
				<p class="text-sm text-destructive" role="alert">{error}</p>
			{:else}
				{@render children()}
			{/if}
		</div>
	</div>
</div>

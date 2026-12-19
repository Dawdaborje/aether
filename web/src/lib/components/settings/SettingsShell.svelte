<script lang="ts">
	import { DetailSkeleton } from '$lib/components/ui/skeleton';
	import { reportError } from '$lib/errors/report';
	import { page } from '$app/state';
	import { settingsCrumbs } from '$lib/components/layout/crumbs';
	import ControlPanel from '$lib/components/layout/shell/ControlPanel.svelte';
	import SettingsNav from '$lib/components/settings/SettingsNav.svelte';
	import { authSession } from '$lib/auth/session.svelte';
	import { orgStore } from '$lib/org/orgStore.svelte';
	import {
		fetchSettingOverrides,
		fetchSettingsCatalog,
		settingsHome,
		type CatalogGroup,
		type SettingsContext,
		type SettingsScope
	} from '$lib/settings/api';
	import { setContext, type Snippet } from 'svelte';
	import { createQuery, useQueryClient } from '@tanstack/svelte-query';

	/** The settings pages of one level: all the global ones, or all of the current organization. */
	let { scope, children }: { scope: SettingsScope; children: Snippet } = $props();

	const home = $derived({
		label:
			scope === 'global'
				? 'Global settings'
				: orgStore.currentName
					? `${orgStore.currentName} settings`
					: 'Organization settings',
		href: settingsHome[scope]
	});

	// General always comes first; the rest keep the order the server gave.
	const isGeneral = (group: CatalogGroup) =>
		group.slug === 'general' || /^general( settings)?$/i.test(group.label);
	const generalFirst = (list: CatalogGroup[]) =>
		[...list].sort((a, b) => Number(isGeneral(b)) - Number(isGeneral(a)));

	const client = useQueryClient();
	const catalogQuery = createQuery(() => ({
		queryKey: ['settings', 'catalog', scope],
		queryFn: () => fetchSettingsCatalog(scope),
		// A super user without a role here only has Appearance, which needs no list.
		enabled: scope === 'global' || authSession.canManageOrg,
		retry: 1
	}));
	const overridesQuery = createQuery(() => ({
		queryKey: ['settings', 'overrides'],
		queryFn: fetchSettingOverrides,
		enabled: scope === 'global',
		retry: 1
	}));
	const groups = $derived<CatalogGroup[]>(generalFirst(catalogQuery.data?.groups ?? []));
	const loading = $derived(catalogQuery.isLoading);
	const error = $derived(catalogQuery.error?.message ?? '');
	$effect(() => {
		if (catalogQuery.error) reportError(catalogQuery.error, 'The settings could not be loaded.');
	});
	$effect(() => {
		if (overridesQuery.error)
			reportError(overridesQuery.error, "The organizations' own settings could not be counted.");
	});

	setContext<SettingsContext>('settings-groups', {
		get scope() {
			return scope;
		},
		get overrides() {
			return overridesQuery.data;
		},
		get groups() {
			return groups;
		},
		setGroups(next: CatalogGroup[]) {
			client.setQueryData(['settings', 'catalog', scope], (old: typeof catalogQuery.data) =>
				old ? { ...old, groups: next } : old
			);
		}
	});
</script>

<ControlPanel crumbs={settingsCrumbs(page.url.pathname, groups, home)} />
<div class="w-full space-y-4 px-4 py-4 md:px-6">
	<p class="text-sm text-muted-foreground">
		{scope === 'global'
			? 'Used by every organization that has not set its own.'
			: `Only for ${orgStore.currentName ?? 'this organization'}. Settings without their own value use the global one.`}
	</p>
	<div class="grid grid-cols-1 gap-6 md:grid-cols-[12rem_minmax(0,1fr)]">
		<SettingsNav {scope} {groups} />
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

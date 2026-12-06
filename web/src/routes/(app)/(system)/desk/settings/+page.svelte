<script lang="ts">
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { authSession } from '$lib/auth/session.svelte';
	import { getContext } from 'svelte';
	import type { CatalogGroup } from '$lib/settings/api';

	type SettingsCtx = { groups: CatalogGroup[] };
	const ctx = getContext<SettingsCtx>('settings-groups');

	const canOpenAppearance = $derived(authSession.canCustomize || authSession.isDeveloper);
	const noTarget = $derived(!authSession.isLoading && !ctx?.groups?.[0]?.slug && !canOpenAppearance);

	// Open the first group; with none, fall through to Appearance if permitted.
	$effect(() => {
		if (authSession.isLoading) return;
		const first = ctx?.groups?.[0]?.slug;
		if (first) {
			void goto(resolve(`/desk/settings/${first}`), { replaceState: true });
		} else if (canOpenAppearance) {
			void goto(resolve('/desk/settings/appearance'), { replaceState: true });
		}
	});
</script>

{#if noTarget}
	<div class="rounded-md border border-dashed border-border bg-card p-8 text-center">
		<p class="font-medium">No settings available</p>
		<p class="mt-1 text-sm text-muted-foreground">
			There are no configurable settings groups for this organization yet.
		</p>
	</div>
{:else}
	<p class="text-sm text-muted-foreground">Opening settings…</p>
{/if}

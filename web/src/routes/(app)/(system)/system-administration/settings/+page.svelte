<script lang="ts">
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { getContext } from 'svelte';
	import { settingsHome, type SettingsContext } from '$lib/settings/api';

	const ctx = getContext<SettingsContext>('settings-groups');
	const first = $derived(ctx.groups[0]?.slug);

	$effect(() => {
		if (first) void goto(resolve(`${settingsHome.global}/${first}`), { replaceState: true });
	});
</script>

<p class="text-sm text-muted-foreground">
	{first ? 'Opening settings…' : 'This installation has no settings to change.'}
</p>

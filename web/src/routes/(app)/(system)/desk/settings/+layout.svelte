<script lang="ts">
	import SettingsShell from '$lib/components/settings/SettingsShell.svelte';

	let { children } = $props();
</script>

<SettingsShell scope="organization" {children} />

<script lang="ts">
	import { onMount } from 'svelte';
	import './layout.css';
	// After layout.css: Carbon CSS is unlayered, so it wins over Tailwind's layers.
	import 'carbon-components-svelte/css/all.css';
	import '@carbon/charts-svelte/styles.css';
	import favicon from '$lib/assets/favicon.svg';
	import { themeStore } from '$lib/theme';
	import { syncCarbonMode } from '$lib/theme/carbonMode.svelte';
	import { authSession } from '$lib/auth/session.svelte';
	import { brandingStore } from '$lib/branding/brandingStore.svelte';
	import { orgStore } from '$lib/org/orgStore.svelte';
	import ConfirmHost from '$lib/components/dialogs/ConfirmHost.svelte';
	import DevModeBanner from '$lib/components/layout/DevModeBanner.svelte';

	let { children } = $props();

	onMount(() => {
		const stopCarbonMode = syncCarbonMode();
		void themeStore.loadFromApi('');
		return stopCarbonMode;
	});

	// The name belongs to the organization: ask again when someone signs in or out, or
	// switches organization.
	$effect(() => {
		void authSession.isUser;
		void orgStore.current;
		void brandingStore.load();
	});
</script>

<svelte:head>
	<link rel="icon" href={favicon} />
	<title>{brandingStore.appName}</title>
</svelte:head>

<div class="h-screen w-full bg-background text-foreground">
	{@render children()}
</div>

<ConfirmHost />
<DevModeBanner />

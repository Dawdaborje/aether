<script lang="ts">
	import { onMount } from 'svelte';
	import './layout.css';
	import favicon from '$lib/assets/favicon.svg';
	import { themeStore } from '$lib/theme';
	import { listenForPreviewTheme } from '$lib/theme/previewFrame';
	import { authSession } from '$lib/auth/session.svelte';
	import { brandingStore } from '$lib/branding/brandingStore.svelte';
	import { orgStore } from '$lib/org/orgStore.svelte';
	import ConfirmHost from '$lib/components/dialogs/ConfirmHost.svelte';
	import StepUpDialog from '$lib/auth/StepUpDialog.svelte';
	import DevModeBanner from '$lib/components/layout/DevModeBanner.svelte';
	import { QueryClientProvider } from '@tanstack/svelte-query';
	import { queryClient } from '$lib/api/query';

	let { children } = $props();

	onMount(() => {
		// Inside the theme editor's window preview the theme comes from the editor.
		const stopPreview = listenForPreviewTheme();
		void themeStore.loadFromApi('');
		return stopPreview;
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
	<link rel="icon" href={brandingStore.faviconUrl || favicon} />
	<title>{brandingStore.appName}</title>
</svelte:head>

<QueryClientProvider client={queryClient}>
	<div class="h-screen w-full bg-background text-foreground">
		{@render children()}
	</div>

	<ConfirmHost />
	<StepUpDialog />
	<DevModeBanner />
</QueryClientProvider>

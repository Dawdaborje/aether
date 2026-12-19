<script lang="ts">
	import { page } from '$app/state';
	import { authSession } from '$lib/auth/session.svelte';
	import { themeStore } from '$lib/theme';
	import CustomLayout from './theme/CustomLayout.svelte';
	import { layoutFor } from './registry';
	import VisitingBar from './VisitingBar.svelte';
	import PluginErrorModal from '$lib/components/errors/PluginErrorModal.svelte';
	import { watchPluginChanges } from '$lib/apps/pluginsChanged';

	let { children } = $props();

	// A plugin (a theme among them) was installed or upgraded: reload the theme and apps live.
	$effect(() => watchPluginChanges());

	// The server's own tools live under `/desk`. The `/apps` launcher is the home page for
	// everyone and uses the organization's theme layout, not the desk chrome.
	const inDesk = $derived(page.route.id?.startsWith('/(app)/(system)/desk') ?? false);

	// A page can ask for its own layout (`<page layout="bare">`); the page's
	// `load` function puts it in route data before anything renders.
	const requested = $derived(
		// `?embed` is a page shown inside another (the list's detail pane): no shell around it.
		page.url.searchParams.has('embed')
			? 'bare'
			: typeof page.data?.layout === 'string'
				? page.data.layout
				: null
	);

	// Otherwise:
	// - visitors get none: public pages carry no application chrome;
	// - super users and developers on `/desk/*` get the theme's layout too, reading the desk's navigation;
	// - everyone else (including `/apps`) gets the organization's active theme.
	//   The desk is for super users only, so a theme that names it falls back to
	//   the default layout for other users.
	const inAdministration = $derived(
		page.route.id?.startsWith('/(app)/(system)/system-administration') ?? false
	);
	const name = $derived.by(() => {
		if (requested) return requested;
		if (!authSession.isUser) return 'bare';
		if (inAdministration) return 'system-administration';
		const themed = themeStore.theme.layout;
		return themed === 'desk' && !authSession.isSuperUser ? 'default' : themed;
	});

	// When the backend's theme reply carries a layout, that layout draws the app, on every page
	// (the desk included). Only a bare page (a visitor, `?embed`, `<page layout="bare">`) skips it.
	// The built-in layouts below are for a reply with no layout of its own.
	const layoutDef = $derived(name === 'bare' ? null : themeStore.theme.layoutDef);

	const Layout = $derived(layoutFor(name));

	// Not over a page shown inside another: that page has the bar already.
	const visiting = $derived(authSession.isVisiting && !page.url.searchParams.has('embed'));
</script>

{#snippet shell()}
	{#if layoutDef}
		<CustomLayout def={layoutDef}>
			{@render children()}
		</CustomLayout>
	{:else}
		<Layout>
			{@render children()}
		</Layout>
	{/if}
{/snippet}

{#if visiting}
	<!-- Layouts are as tall as the window; under the bar they take what is left. -->
	<div class="flex h-dvh flex-col">
		<VisitingBar />
		<div class="min-h-0 flex-1 overflow-y-auto [&>.h-dvh]:h-full [&>.h-screen]:h-full">
			{@render shell()}
		</div>
	</div>
{:else}
	{@render shell()}
{/if}

<!-- Failed plugin calls and plugins that did not load pop up here, on every page. -->
<PluginErrorModal />

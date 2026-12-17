<script lang="ts">
	import { untrack, type Snippet } from 'svelte';
	import { page } from '$app/state';
	import { groupAppMenus } from '../shell/groupAppMenus';
	import { navChildren } from './nav/navChildren.svelte';
	import { afterNavigate } from '$app/navigation';
	import { appsStore } from '$lib/apps/appsStore.svelte';
	import { authSession } from '$lib/auth/session.svelte';
	import ScreenSearchPalette from '$lib/search/ScreenSearchPalette.svelte';
	import type { LayoutDef } from '$lib/theme/types';
	import { ensureManual } from '$lib/manuals/ensureManual';
	import BreadcrumbsBlock from './blocks/BreadcrumbsBlock.svelte';
	import Region from './Region.svelte';
	import { ShellState, setShellState, type NavSource } from './shellContext.svelte';

	let { def: given, children }: { def: LayoutDef; children: Snippet } = $props();

	// Every layout shows the page manual, even one stored before the `manual` block existed.
	const def = $derived(ensureManual(given));

	const shell = setShellState(new ShellState());

	afterNavigate(() => {
		shell.sidebarOpen = false;
	});

	/** The navigation the layout reads: the `source` of its first `app-menu` or `nav` block. */
	const navSource = $derived.by((): NavSource => {
		for (const region of Object.values(def.regions ?? {})) {
			for (const block of region?.blocks ?? []) {
				const source = block.props?.source;
				if ((block.type === 'app-menu' || block.type === 'nav') && typeof source === 'string') {
					// `footer` is a second list the block reads itself; it never picks the layout's navigation.
					if (
						source === 'desk' ||
						source === 'system-administration' ||
						source === 'manage' ||
						source === 'theme'
					)
						return source;
				}
			}
		}
		return 'theme';
	});
	$effect.pre(() => {
		shell.navSource = navSource;
	});

	// The open app, so a theme's `apps` colours (`:root[data-app]`) apply while it is open.
	$effect(() => {
		const app = shell.installedApp?.plugin ?? null;
		if (app) document.documentElement.dataset.app = app;
		else delete document.documentElement.dataset.app;
		return () => delete document.documentElement.dataset.app;
	});

	// Listed again after each navigation, so a record just made or removed shows.
	$effect(() => {
		void page.url.pathname;
		const listing = shell.installedApp?.menus;
		if (listing?.length) untrack(() => navChildren.load(groupAppMenus(listing)));
	});

	// App menus and the home menu list the installed apps.
	$effect(() => {
		if (authSession.isUser && appsStore.apps === null) void appsStore.load();
	});

	const regions = $derived(def.regions ?? {});
	/** The layout draws its own trail, so the shell adds none. */
	const ownTrail = $derived(JSON.stringify(regions).includes('"type":"breadcrumbs"'));
	const sideLeft = $derived(
		regions.sidebar && regions.sidebar.position !== 'right' ? regions.sidebar : null
	);
	const sideRight = $derived(regions.sidebar?.position === 'right' ? regions.sidebar : null);
</script>

<!--
	A layout built from regions and blocks (`layouts/<name>.json`). The built-in default
	and desk layouts use this too; see `builtins.ts`.
-->
<div class="flex h-screen flex-col overflow-hidden bg-canvas" data-layout={def.name}>
	{#if regions.banner}<Region name="banner" region={regions.banner} />{/if}
	{#if regions.topbar}<Region name="topbar" region={regions.topbar} />{/if}
	{#if regions.subbar}<Region name="subbar" region={regions.subbar} />{/if}
	<div class="flex min-h-0 flex-1">
		{#if (sideLeft?.overlay || sideRight?.overlay) && shell.sidebarOpen}
			<button
				type="button"
				tabindex="-1"
				aria-label="Close sidebar"
				onclick={() => (shell.sidebarOpen = false)}
				class="fixed inset-x-0 top-12 bottom-0 z-30 cursor-default bg-foreground/20 md:hidden"
			></button>
		{/if}
		{#if sideLeft}<Region name="sidebar" region={sideLeft} />{/if}
		<!-- Scrolls for ordinary pages; full-height children (e.g. models studio) manage their own panes. -->
		<main
			id="content"
			tabindex="-1"
			class="flex min-h-0 min-w-0 flex-1 flex-col overflow-y-auto outline-none"
			data-part="shell.content"
		>
			<!-- Every signed-in page says where it is; visitors on public pages get no trail. -->
			{#if !ownTrail && authSession.isUser}
				<div class="tone-muted shrink-0 px-4 pt-2 md:px-6">
					<BreadcrumbsBlock block={{ type: 'breadcrumbs' }} />
				</div>
			{/if}
			<!-- With a footer the page must grow with its content (no `min-h-0`), or the footer is drawn over it. -->
			<div class="flex flex-1 flex-col {regions.footer ? '' : 'min-h-0'}">{@render children()}</div>
			{#if regions.footer}<Region name="footer" region={regions.footer} />{/if}
		</main>
		{#if regions.aside}<Region name="aside" region={regions.aside} />{/if}
		{#if sideRight}<Region name="sidebar" region={sideRight} />{/if}
	</div>
	{#if regions.bottombar}<Region name="bottombar" region={regions.bottombar} />{/if}
</div>

<!-- Ctrl/⌘+K and plugin shortcuts work in every layout, with or without a `search` block. -->
<ScreenSearchPalette />

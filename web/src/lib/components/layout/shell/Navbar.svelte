<script lang="ts">
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import { page } from '$app/state';
	import * as DropdownMenu from '$lib/components/ui/dropdown-menu/index.js';
	import { authSession } from '$lib/auth/session.svelte';
	import { companyStore } from '$lib/company/companyStore.svelte';
	import { orgStore } from '$lib/org/orgStore.svelte';
	import type { ThemeNav } from '$lib/theme/types';
	import { activeApp, activeInstalledApp, navHref } from '../nav';
	import { resolve } from '$app/paths';
	import { appsStore } from '$lib/apps/appsStore.svelte';
	import HomeMenu from './HomeMenu.svelte';
	import ScreenSearchBar from '$lib/search/ScreenSearchBar.svelte';
	import NotificationBell from '$lib/notifications/NotificationBell.svelte';
	import UserMenu from './UserMenu.svelte';

	let { nav }: { nav: ThemeNav } = $props();

	// The member launcher at `/apps` — not `/desk/apps`.
	const onApps = $derived(page.route.id?.startsWith('/(app)/(system)/apps') ?? false);
	const pagePlugin = $derived(
		typeof page.data?.body?.plugin === 'string' ? (page.data.body.plugin as string) : null
	);
	// Theme nav wins when it matches; otherwise the installed `[app]` for this path.
	const themeApp = $derived(activeApp(nav, page.url.pathname));
	const installedApp = $derived(
		themeApp ? null : activeInstalledApp(appsStore.apps, page.url.pathname, pagePlugin)
	);
	const brand = $derived(
		onApps ? 'Apps' : (themeApp?.label ?? installedApp?.label ?? nav.header ?? 'Aether')
	);

	// The home menu lists the installed apps, so make sure they are loaded on every page.
	$effect(() => {
		if (authSession.isUser && appsStore.apps === null) void appsStore.load();
	});
</script>

<!--
	Slim top bar: home menu, current app name, systray. App page menus live in the
	left sidebar (see AppNavSidebar), not here.
-->
<header
	class="sticky top-0 z-30 flex h-12 shrink-0 items-center gap-1 border-b border-sidebar-border bg-sidebar px-2 text-sidebar-foreground"
>
	<HomeMenu />

	{#if onApps}
		<span class="mx-1.5 text-[15px] font-semibold tracking-tight text-sidebar-foreground"
			>{brand}</span
		>
	{:else}
		<!-- eslint-disable svelte/no-navigation-without-resolve -- navHref() applies the base path -->
		<a
			href={navHref('/apps')}
			title="Back to apps"
			class="mx-1.5 rounded-md px-1.5 py-0.5 text-[15px] font-semibold tracking-tight text-sidebar-foreground transition outline-none hover:bg-sidebar-accent hover:text-sidebar-accent-foreground focus-visible:ring-2 focus-visible:ring-sidebar-ring"
		>
			{brand}
		</a>
		<!-- eslint-enable svelte/no-navigation-without-resolve -->
	{/if}

	<div class="flex-1"></div>

	{#if authSession.isUser}
		<ScreenSearchBar />
	{/if}

	<div class="flex items-center gap-2 pr-1">
		{#if authSession.isDeveloper}
			<span
				class="hidden rounded-full bg-sidebar-primary/15 px-2.5 py-0.5 text-[10px] font-semibold tracking-[0.14em] text-sidebar-primary uppercase ring-1 ring-sidebar-primary/30 ring-inset sm:inline"
				>{authSession.isSuperUser ? 'Super user' : 'Developer'}</span
			>
		{/if}
		{#if authSession.isUser}
			<NotificationBell />
		{/if}
		{#if companyStore.available && companyStore.currentName}
			<button
				type="button"
				disabled={!companyStore.canSwitch}
				onclick={() => companyStore.openSwitcher()}
				aria-label="Switch company"
				title={companyStore.canSwitch ? 'Switch company' : 'Working company'}
				class="flex h-8 max-w-44 items-center gap-1.5 rounded-md px-2.5 text-[13px] text-sidebar-foreground/85 transition outline-none enabled:cursor-pointer enabled:hover:bg-sidebar-accent enabled:hover:text-sidebar-accent-foreground disabled:cursor-default"
			>
				<span class="truncate">{companyStore.currentName}</span>
				{#if companyStore.canSwitch}<AppIcon name="chevron-down" class="size-3 shrink-0 opacity-60" />{/if}
			</button>
		{/if}
		{#if orgStore.currentName && !orgStore.isSingle}
			<span
				aria-label="Organization"
				class="flex h-8 items-center gap-1.5 rounded-md px-2.5 text-[13px] text-sidebar-foreground/85"
			>
				<span class="size-1.5 rounded-full bg-sidebar-primary"></span>
				{orgStore.currentName}
			</span>
		{/if}
		<UserMenu tone="on-primary" />
	</div>
</header>

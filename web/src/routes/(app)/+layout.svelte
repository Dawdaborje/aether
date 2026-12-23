<script lang="ts">
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { navigating, page } from '$app/state';
	import AppShell from '$lib/components/layout/AppShell.svelte';
	import CompanySwitcherModal from '$lib/components/layout/CompanySwitcherModal.svelte';
	import BootstrapLoading from '$lib/components/errors/BootstrapLoading.svelte';
	import ServerUnavailable from '$lib/components/errors/ServerUnavailable.svelte';
	import { authSession } from '$lib/auth/session.svelte';
	import { gotoLogin } from '$lib/auth/landing';
	import { ServerUnavailableError } from '$lib/auth/api';
	import { appsStore } from '$lib/apps/appsStore.svelte';
	import { companyStore } from '$lib/company/companyStore.svelte';
	import { orgStore } from '$lib/org/orgStore.svelte';
	import { queryClient } from '$lib/api/query';
	import { themeStore } from '$lib/theme';
	import { onDestroy, onMount } from 'svelte';
	import NotificationToasts from '$lib/notifications/NotificationToasts.svelte';
	import ManualFab from '$lib/manuals/ManualFab.svelte';
	import ManualPanel from '$lib/manuals/ManualPanel.svelte';
	import { notificationsStore } from '$lib/notifications/notificationsStore.svelte';
	import { startSessionPresence, stopSessionPresence } from '$lib/realtime/session';

	let { children } = $props();

	// Plugin pages are served by the catch-all route. An anonymous browser may
	// open one; the page API answers 401 (log in), 403 or 404 itself, so only
	// the rest of the app needs a login up front.
	const isPluginPage = $derived(page.route.id === '/(app)/(org)/[...slug]');

	// A bare page (`<page layout="bare">`, e.g. a public guest portal, or `?embed`) carries no
	// application chrome, so the manual button and modals do not belong on it either.
	const bare = $derived(page.url.searchParams.has('embed') || page.data?.layout === 'bare');

	let ready = $state(false);
	/** Bootstrap: fetch to the API failed (process down, proxy refused, DB outage). */
	let unavailable = $state(false);
	let attempt = $state(0);
	const RETRY_MS = 3000;
	/** Avoid a flash on instant navigations; page loads often take seconds. */
	const NAV_BANNER_DELAY_MS = 120;
	/** Brief stream blips should not flash a banner; sustained outage should. */
	const OUTAGE_BANNER_DELAY_MS = 1500;
	// `$app/state`'s `navigating` is always an object; idle is `to === null`.
	const isNavigating = $derived(navigating.to !== null);
	let showNavBanner = $state(false);
	let showOutageBanner = $state(false);

	$effect(() => {
		if (!isNavigating) {
			showNavBanner = false;
			return;
		}
		const timer = setTimeout(() => {
			showNavBanner = true;
		}, NAV_BANNER_DELAY_MS);
		return () => clearTimeout(timer);
	});

	$effect(() => {
		if (!ready || !notificationsStore.unreachable) {
			showOutageBanner = false;
			return;
		}
		const timer = setTimeout(() => {
			showOutageBanner = true;
		}, OUTAGE_BANNER_DELAY_MS);
		return () => clearTimeout(timer);
	});

	onDestroy(() => {
		notificationsStore.stop();
		stopSessionPresence();
	});

	// Notifications belong to an organization: switching starts a fresh stream.
	let streamOrg = orgStore.current;
	$effect(() => {
		const current = orgStore.current;
		if (ready && current !== streamOrg) {
			const first = !streamOrg;
			streamOrg = current;
			notificationsStore.restart();
			// Presence belongs to an organization too; the first organization chosen at start-up is not a switch.
			if (!first) {
				// What is cached belongs to the organization that was left.
				queryClient.clear();
				stopSessionPresence();
				startSessionPresence();
			}
		}
	});

	onMount(async () => {
		// Who the user is, which organizations they have and the organization's
		// theme do not depend on each other, so they are fetched together: the page
		// waits for the slowest of them, not for the sum.
		const hadOrganization = orgStore.current !== null;
		for (;;) {
			try {
				await Promise.all([
					authSession.load(),
					orgStore.load().catch(() => undefined),
					themeStore.loadFromApi('')
				]);
				unavailable = false;
				attempt = 0;
				break;
			} catch (err) {
				// Only an outage is retried; anything else is a real bug.
				if (!(err instanceof ServerUnavailableError)) throw err;
				unavailable = true;
				attempt += 1;
				await new Promise((done) => setTimeout(done, RETRY_MS));
			}
		}
		// In no organization yet: the list of apps would be empty. Other pages (their account, approving the app) are for them too.
		const homeless = orgStore.loaded && !orgStore.current && !orgStore.memberships.length;
		if (authSession.isUser && !authSession.isSuperUser && homeless && page.route.id?.endsWith('/apps')) {
			await goto(resolve('/start'), { replaceState: true });
			return;
		}
		if (authSession.isUser || isPluginPage) {
			// The theme was requested before the organization was known (the first
			// visit of a header-tenancy deployment): ask again now that it is.
			if (authSession.isUser && !hadOrganization && orgStore.current) {
				await themeStore.loadFromApi('');
			}
			if (authSession.isUser) {
				void appsStore.load();
				if (orgStore.current) void companyStore.load();
			}
			notificationsStore.start();
			// Counted as online while any page is open, idle when the page does not show people.
			if (authSession.isUser) startSessionPresence();
			ready = true;
			return;
		}
		void gotoLogin((page.url.pathname.replace(/^\/web/, '') || '/') + page.url.search);
	});
</script>

<div class="flex w-full flex-col">
	<NotificationToasts />
	{#if !ready}
		{#if unavailable}
			<ServerUnavailable retrying {attempt} />
		{:else}
			<BootstrapLoading />
		{/if}
	{:else}
		{#if showOutageBanner}
			<ServerUnavailable variant="banner" retrying onRetry={() => notificationsStore.restart()} />
		{/if}
		{#if showNavBanner}
			<div
				class="pointer-events-none fixed inset-x-0 top-0 z-50 h-1 w-full overflow-hidden bg-primary/10"
				role="progressbar"
				aria-busy="true"
				aria-label="Loading page"
			>
				<div
					class="h-full w-1/3 animate-[loading_1.1s_ease-in-out_infinite] rounded-full bg-primary/60"
				></div>
			</div>
		{/if}
		<AppShell>
			{@render children()}
		</AppShell>
		{#if authSession.isUser && !bare}
			<CompanySwitcherModal />
			<!-- Outside every layout: shows when no layout's manual button can be seen. -->
			<ManualFab />
			<ManualPanel />
		{/if}
	{/if}
</div>

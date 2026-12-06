<script lang="ts">
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import { authSession } from '$lib/auth/session.svelte';

	let { children } = $props();

	const routeId = $derived(page.route.id ?? '');

	// `/apps` is the home launcher for every logged-in member.
	// `/profile` is self-service account settings for every signed-in user.
	// `/users` and `/roles` are for org owner / org_admin / user_manager.
	// `/schedules` is for developers of the current org.
	// `/desk/settings` is for org owner / org_admin.
	// Being a developer opens none of those: they go by the roles held, like anyone's.
	// The rest of `/desk` (Apps, Organizations, Schedules, Mantle, Health, Bridges, Studio) is for
	// developers only; `/system-administration/users` is for nobody.
	// Legacy desk URLs (`/organizations`, …) stay reachable so they can 308 to `/desk/…`.
	const onApps = $derived(routeId.startsWith('/(app)/(system)/apps'));
	// `/manuals` is the end-user help, for every signed-in member; the server decides what each one sees.
	// Keep in step with `SCREENS` in facets/core/src/system_screens.rs.
	const onManuals = $derived(
		routeId === '/(app)/(system)/manuals' || routeId.startsWith('/(app)/(system)/manuals/')
	);
	// `/assistant` is the AI chat, for every signed-in member (the server decides whether AI is on).
	const onAssistant = $derived(routeId === '/(app)/(system)/assistant');
	const onProfile = $derived(
		routeId === '/(app)/(system)/profile' || routeId.startsWith('/(app)/(system)/profile/')
	);
	const onUsers = $derived(
		routeId === '/(app)/(system)/users' || routeId.startsWith('/(app)/(system)/users/')
	);
	const onRoles = $derived(
		routeId === '/(app)/(system)/roles' || routeId.startsWith('/(app)/(system)/roles/')
	);
	const onSchedules = $derived(
		routeId === '/(app)/(system)/schedules' || routeId.startsWith('/(app)/(system)/schedules/')
	);
	const onDeskSettings = $derived(
		routeId === '/(app)/(system)/desk/settings' ||
			routeId.startsWith('/(app)/(system)/desk/settings/')
	);
	const onDesk = $derived(routeId.startsWith('/(app)/(system)/desk'));
	// System administration (the organization and its people) was part of the desk and keeps its rules.
	const onAdministration = $derived(routeId.startsWith('/(app)/(system)/system-administration'));
	const under = (prefix: string) => routeId === prefix || routeId.startsWith(`${prefix}/`);
	// Only the list is closed: a member's detail page is opened from an organization's Members tab.
	const onClosedDesk = $derived(routeId === '/(app)/(system)/system-administration/users');
	// An organization's people, roles and schedules in the desk: the same permissions as `/users`, …
	const onOrgMembers = $derived(under('/(app)/(system)/system-administration/organizations/[db]/members'));
	const onOrgRoles = $derived(under('/(app)/(system)/system-administration/organizations/[db]/roles'));
	const onOrgSchedules = $derived(under('/(app)/(system)/system-administration/organizations/[db]/schedules'));
	const onOrgManagement = $derived(onOrgMembers || onOrgRoles || onOrgSchedules);
	const onLegacyDesk = $derived(
		[
			'/(app)/(system)/organizations',
			'/(app)/(system)/bridges',
			'/(app)/(system)/settings',
			'/(app)/(system)/studio'
		].some((prefix) => routeId === prefix || routeId.startsWith(`${prefix}/`))
	);
	const allowed = $derived(
		onApps ||
			onAssistant ||
			onManuals ||
			onProfile ||
			(onUsers && authSession.canManageUsers) ||
			(onRoles && authSession.canManageRoles) ||
			(onSchedules && authSession.isOrgDeveloper) ||
			(onDeskSettings && (authSession.canManageOrg || authSession.isDeveloper)) ||
			(onOrgMembers && authSession.isDeveloper && authSession.canManageUsers) ||
			(onOrgRoles && authSession.isDeveloper && authSession.canManageRoles) ||
			(onOrgSchedules && authSession.isDeveloper && authSession.isOrgDeveloper) ||
			(authSession.isDeveloper &&
				!onDeskSettings &&
				!onClosedDesk &&
				!onOrgManagement &&
				(onDesk || onAdministration || onLegacyDesk))
	);

	$effect(() => {
		if (!allowed) void goto(resolve('/apps'));
	});
</script>

{#if allowed}
	{@render children()}
{/if}

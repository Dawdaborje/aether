<script lang="ts">
	import { themeStore } from '$lib/theme';
	import NavMenu from '../NavMenu.svelte';
	import UserMenu from '../shell/UserMenu.svelte';
	import ManualButton from '$lib/manuals/ManualButton.svelte';
	import { authSession } from '$lib/auth/session.svelte';
	import { builtInNav, pluginNavItems } from '../nav';
	import { appsStore } from '$lib/apps/appsStore.svelte';
	import { orgStore } from '$lib/org/orgStore.svelte';

	const nav = $derived(
		themeStore.theme.nav ??
			builtInNav(
				authSession.isSuperUser,
				authSession.canManageUsers,
				authSession.canManageOrg,
				authSession.isDeveloper,
				authSession.canManageRoles,
				orgStore.administered
			)
	);
</script>

<nav
	class="flex items-center justify-between border-b border-border bg-primary px-6 py-4 text-primary-foreground"
>
	<h1 class="type-title">{nav.header ?? themeStore.theme.label}</h1>
	<div class="flex items-center gap-4">
		<NavMenu items={nav.items} />
		<ManualButton tone="on-primary" />
		<UserMenu tone="on-primary" />
	</div>
</nav>

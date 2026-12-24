<script lang="ts">
	import { page } from '$app/state';
	import { base } from '$app/paths';
	import { authSession } from '$lib/auth/session.svelte';
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import { iconRef } from '$lib/icons';
	import { settingsHome, type CatalogGroup, type SettingsScope } from '$lib/settings/api';

	let { scope, groups = [] }: { scope: SettingsScope; groups?: CatalogGroup[] } = $props();

	// Appearance, customization, save hooks and the edge belong to one organization.
	const own = $derived(scope === 'organization');

	const links = $derived([
		...groups.map((group) => ({
			label: group.label.replace(/ Settings$/i, ''),
			href: `${base}${settingsHome[scope]}/${group.slug}`,
			icon: iconRef(group.icon) ?? 'settings'
		})),
		// Choosing the theme is for super users; adjusting it needs `ui.customize` (the server checks both).
		...(own && (authSession.canCustomize || authSession.isSuperUser)
			? [{ label: 'Appearance', href: `${base}/desk/settings/appearance`, icon: 'palette' }]
			: []),
		...(own && authSession.canCustomize
			? [
					{ label: 'Customization', href: `${base}/desk/settings/customization`, icon: 'layout' },
					// Hooks also need `hook.manage`; the server says so when it is missing.
					{ label: 'Save hooks', href: `${base}/desk/settings/hooks`, icon: 'zap' }
				]
			: []),
		...(own && authSession.canManageOrg
			? [{ label: 'Edge', href: `${base}/desk/settings/edge`, icon: 'network' }]
			: [])
	]);
</script>

<nav aria-label="Settings" class="md:sticky md:top-4 md:self-start">
	<ul class="flex gap-1 overflow-x-auto md:flex-col md:overflow-visible">
		{#each links as link (link.href)}
			{@const active = page.url.pathname === link.href}
			<li>
				<!-- eslint-disable svelte/no-navigation-without-resolve -- hrefs carry the app's base path -->
				<a
					href={link.href}
					aria-current={active ? 'page' : undefined}
					class="flex items-center gap-2.5 rounded-sm px-3 py-2 text-sm whitespace-nowrap transition-colors {active
						? 'bg-accent font-medium text-accent-foreground'
						: 'text-muted-foreground hover:bg-muted hover:text-foreground'}"
				>
					<!-- shrink-0: a long label (Document parsing (OCR)) must not squeeze the icon away. -->
					<AppIcon name={link.icon} class="size-4 shrink-0" />
					<span class="min-w-0 truncate" title={link.label}>{link.label}</span>
				</a>
				<!-- eslint-enable svelte/no-navigation-without-resolve -->
			</li>
		{/each}
	</ul>
</nav>

<script lang="ts">
	import { themeStore } from '$lib/theme/themeStore.svelte';
	import { iconRef } from '$lib/icons';
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import type { AppCategory, AppTileData } from './types';
	import { appAccent } from '$lib/apps/accent';

	let {
		category,
		count,
		apps = [],
		onclick
	}: {
		category: AppCategory;
		count: number;
		/** Member apps — used for a mosaic when the folder has no logo/icon. */
		apps?: AppTileData[];
		onclick: () => void;
	} = $props();

	const Icon = $derived(iconRef(category.icon));
	// A folder is drawn as the theme's launcher draws an app, so the two never sit side by side in different styles.
	const variant = $derived(themeStore.theme.tokens.launcher?.variant ?? 'grid');
	let logoFailed = $state(false);
	const showLogo = $derived(Boolean(category.logo_url) && !logoFailed);

	/** Up to four members with a logo or Lucide icon for the mosaic fallback. */
	const previews = $derived(
		apps.filter((app) => Boolean(app.logo_url) || Boolean(app.icon)).slice(0, 4)
	);

	$effect(() => {
		void category.logo_url;
		logoFailed = false;
	});
</script>

<button
	type="button"
	data-part="apps.folder"
	data-variant={variant}
	class="group block h-full w-full outline-none"
	{onclick}
>
	<div
		class="flex h-full gap-3 rounded-tile p-4 transition-colors group-hover:bg-layer-hover group-focus-visible:outline-2 group-focus-visible:-outline-offset-2 group-focus-visible:outline-ring {variant ===
		'list'
			? 'flex-row items-center p-2 text-left'
			: variant === 'cards'
				? 'flex-col items-start border border-border bg-card text-left'
				: 'flex-col items-center text-center'}"
	>
		<span
			class="flex size-14 shrink-0 items-center justify-center overflow-hidden rounded-tile sm:size-16"
			style="background-color: color-mix(in oklab, {appAccent(
				category.id
			)} 14%, transparent); color: {appAccent(category.id)}"
			aria-hidden="true"
		>
			{#if showLogo && category.logo_url}
				<img
					src={category.logo_url}
					alt=""
					class="size-10 object-contain sm:size-12"
					onerror={() => (logoFailed = true)}
				/>
			{:else if Icon}
				<AppIcon name={Icon} class="size-7" />
			{:else if previews.length > 0}
				<span class="grid size-10 grid-cols-2 gap-0.5 sm:size-12 sm:gap-1">
					{#each previews as app (app.plugin)}
						{@const MemberIcon = iconRef(app.icon)}
						<span
							class="flex items-center justify-center overflow-hidden rounded"
							style="background-color: color-mix(in oklab, {appAccent(
								app.plugin
							)} 20%, transparent); color: {appAccent(app.plugin)}"
						>
							{#if app.logo_url}
								<img src={app.logo_url} alt="" class="size-full object-contain p-0.5" />
							{:else if MemberIcon}
								<AppIcon name={MemberIcon} class="size-3" />
							{/if}
						</span>
					{/each}
				</span>
			{:else}
				<span class="text-xl font-semibold">
					{category.label.charAt(0).toUpperCase()}
				</span>
			{/if}
		</span>
		<div class="max-w-full min-w-0 space-y-0.5">
			<span class="block truncate text-sm font-medium">{category.label}</span>
			{#if category.description}
				<span class="line-clamp-2 block text-xs leading-snug text-muted-foreground">
					{category.description}
				</span>
			{:else}
				<span class="block text-xs text-muted-foreground">
					{count} app{count === 1 ? '' : 's'}
				</span>
			{/if}
		</div>
	</div>
</button>

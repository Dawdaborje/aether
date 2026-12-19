<script lang="ts">
	import { DetailSkeleton } from '$lib/components/ui/skeleton';
	import { reportError } from '$lib/errors/report';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { apiFetch } from '$lib/api/client';
	import { authSession } from '$lib/auth/session.svelte';
	import { Button } from '$lib/components/ui/button';
	import ThemeEditor from '$lib/components/settings/ThemeEditor.svelte';
	import ThemePreview from '$lib/components/settings/ThemePreview.svelte';
	import { orgStore } from '$lib/org/orgStore.svelte';
	import { defaultTheme, themeStore } from '$lib/theme';
	import { browser } from '$app/environment';
	import { createMutation, createQuery, useQueryClient } from '@tanstack/svelte-query';
	import AppIcon from '$lib/icons/AppIcon.svelte';

	interface ThemeEntry {
		name: string;
		label: string;
		layout: string;
		preview: { background: string; foreground: string; primary: string; sidebar: string };
	}

	const client = useQueryClient();
	// Picking a theme is for super users; others only see the editor.
	const themesQuery = createQuery(() => ({
		queryKey: ['themes', orgStore.current],
		queryFn: async () => {
			const res = await apiFetch('/api/ui/themes');
			if (!res.ok) throw new Error('The themes could not be loaded.');
			return (await res.json()) as { themes?: ThemeEntry[]; active?: string | null };
		},
		enabled: browser && authSession.isSuperUser,
		retry: 1
	}));
	const themes = $derived<ThemeEntry[]>(themesQuery.data?.themes ?? []);
	/** The organization's active theme; null means the built-in default. */
	const active = $derived<string | null>(themesQuery.data?.active ?? null);
	const loading = $derived(
		authSession.isSuperUser && themesQuery.isPending && !themesQuery.isError
	);
	const activateMutation = createMutation(() => ({
		mutationFn: async (name: string | null) => {
			const res = await apiFetch('/api/ui/themes/active', {
				method: 'POST',
				headers: { 'Content-Type': 'application/json' },
				body: JSON.stringify({ name })
			});
			if (!res.ok) {
				const body = await res.json().catch(() => ({}));
				throw new Error(body.error ?? 'The theme could not be changed.');
			}
		},
		onSettled: () => client.invalidateQueries({ queryKey: ['themes'] })
	}));
	let busy = $state<string | null>(null);
	let error = $state('');

	const builtIn = defaultTheme.tokens.light;

	/** The built-in default and the installed themes, with the one in use first. */
	const ordered = $derived.by(() => {
		const entries: {
			name: string | null;
			label: string;
			layout: string;
			preview: ThemeEntry['preview'];
		}[] = [
			{
				name: null,
				label: 'Default theme',
				layout: 'default',
				preview: {
					background: builtIn.background,
					foreground: builtIn.foreground,
					primary: builtIn.primary,
					sidebar: builtIn.sidebar
				}
			},
			...themes
		];
		return [
			...entries.filter((e) => e.name === active),
			...entries.filter((e) => e.name !== active)
		];
	});

	/** The editor is drawn again after the theme changes, so it edits the theme now active. */
	let editorKey = $state(0);

	// Picking the theme is for super users and adjusting it for `ui.customize`; anyone else is sent
	// back to Settings.
	$effect(() => {
		if (!authSession.isLoading && !authSession.canCustomize && !authSession.isSuperUser) {
			void goto(resolve('/desk/settings'), { replaceState: true });
		}
	});

	$effect(() => {
		if (themesQuery.error)
			error = reportError(themesQuery.error, 'The themes could not be loaded.');
	});

	/** Make `name` the organization's theme; `null` returns to the built-in default. */
	async function activate(name: string | null) {
		busy = name ?? '__default__';
		error = '';
		try {
			await activateMutation.mutateAsync(name);
			await themeStore.loadFromApi('');
			editorKey += 1;
		} catch (err) {
			error = reportError(err, 'The theme could not be changed.');
		} finally {
			busy = null;
		}
	}
</script>

<section class="space-y-5">
	<div class="space-y-1">
		<h2 class="text-lg font-semibold tracking-tight">Appearance</h2>
		<p class="text-sm text-muted-foreground">
			The theme sets the colours, layout and navigation for this organization.
			{#if authSession.isSuperUser}Install more themes as plugins.{/if}
		</p>
	</div>

	{#if loading}
		<DetailSkeleton fields={4} label="Loading themes…" />
	{:else if !orgStore.current}
		<div class="space-y-3 rounded-md border border-dashed border-border bg-card p-8 text-center">
			<p class="font-medium">Appearance is set per organization</p>
			<p class="text-sm text-muted-foreground">This installation has no organization yet.</p>
		</div>
	{:else}
		{#if error}
			<p class="text-sm text-destructive" role="alert">{error}</p>
		{/if}

		{#if authSession.isSuperUser}
			<ul class="grid gap-4 sm:grid-cols-2 xl:grid-cols-3">
				{#each ordered as entry (entry.name ?? '__default__')}
					{@const isActive = entry.name === active}
					<li
						class="space-y-3 rounded-md border bg-card p-4 shadow-xs {isActive
							? 'border-primary ring-1 ring-primary'
							: 'border-border'}"
						aria-current={isActive ? 'true' : undefined}
					>
						<ThemePreview {...entry.preview} />
						<div class="flex items-start justify-between gap-2">
							<div>
								<p class="flex items-center gap-1.5 text-sm font-semibold">
									{#if entry.name === null}<AppIcon
											name="carbon"
											class="size-4"
											aria-label="IBM Carbon"
										/>{/if}
									{entry.label}
								</p>
								<p class="text-xs text-muted-foreground">
									{#if entry.name === null}
										Built-in default · uses IBM Carbon
									{:else}
										<span class="font-mono">{entry.name}</span> · {entry.layout} layout
									{/if}
								</p>
							</div>
							{#if isActive}
								<span class="text-xs font-semibold tracking-widest text-primary uppercase"
									>Active</span
								>
							{:else}
								<Button
									size="sm"
									variant="outline"
									disabled={busy !== null}
									onclick={() => activate(entry.name)}
								>
									{busy === (entry.name ?? '__default__') ? 'Applying…' : 'Use this'}
								</Button>
							{/if}
						</div>
					</li>
				{/each}
			</ul>

			{#if themes.length === 0}
				<p class="text-sm text-muted-foreground">
					No theme plugins are installed for this organization, so the built-in default is in use.
				</p>
			{/if}
		{/if}

		{#if authSession.canCustomize}
			{#key editorKey}
				<ThemeEditor />
			{/key}
		{/if}
	{/if}
</section>

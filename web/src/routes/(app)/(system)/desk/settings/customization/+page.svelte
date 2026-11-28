<script lang="ts">
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { authSession } from '$lib/auth/session.svelte';
	import { Button } from '$lib/components/ui/button';
	import { Input } from '$lib/components/ui/input';
	import { Label } from '$lib/components/ui/label';
	import { DetailSkeleton } from '$lib/components/ui/skeleton';
	import OverlayEditor from '$lib/components/settings/OverlayEditor.svelte';
	import { reportError } from '$lib/errors/report';
	import { createMutation, useQueryClient } from '@tanstack/svelte-query';
	import { orgStore } from '$lib/org/orgStore.svelte';
	import {
		OverlayRefused,
		createOverlay,
		exportOverlays,
		fetchPage,
		fetchPages,
		importOverlays,
		type CustomizablePage,
		type PageMetadata
	} from '$lib/customize/overlaysApi';

	/**
	 * Settings → Customization: pick a page of an installed plugin and change how it looks for
	 * this organization (or some of its roles) with overlays, without editing the plugin. Needs
	 * `ui.customize`; the server checks it on every call.
	 */

	const client = useQueryClient();
	// Reads are always fresh here: the editor works on its own copy, and overlays change under it.
	const pagesNow = () =>
		client.fetchQuery({ queryKey: ['overlays', 'pages'], queryFn: fetchPages, staleTime: 0 });
	const pageNow = (route: string) =>
		client.fetchQuery({
			queryKey: ['overlays', 'page', route],
			queryFn: () => fetchPage(route),
			staleTime: 0
		});
	const create = createMutation(() => ({
		mutationFn: (input: { route: string; label: string }) =>
			createOverlay(input.route, input.label, []),
		onSettled: () => client.invalidateQueries({ queryKey: ['overlays'] })
	}));
	const importMutation = createMutation(() => ({
		mutationFn: (data: unknown) => importOverlays(data),
		onSettled: () => client.invalidateQueries({ queryKey: ['overlays'] })
	}));

	let pages = $state<CustomizablePage[]>([]);
	let loading = $state(true);
	let error = $state('');
	let notice = $state('');
	let filter = $state('');
	let selectedRoute = $state<string | null>(null);
	let meta = $state<PageMetadata | null>(null);
	let selectedOverlay = $state<string | null>(null);
	let newLabel = $state('');
	let busy = $state<string | null>(null);
	let importInput = $state<HTMLInputElement | null>(null);

	const shown = $derived(
		pages.filter((page) => {
			const needle = filter.trim().toLowerCase();
			return (
				!needle ||
				page.route.toLowerCase().includes(needle) ||
				page.title.toLowerCase().includes(needle) ||
				page.plugin.toLowerCase().includes(needle)
			);
		})
	);
	const activeOverlays = $derived(meta?.overlays.filter((o) => o.state === 'active') ?? []);
	const archivedOverlays = $derived(meta?.overlays.filter((o) => o.state === 'archived') ?? []);

	$effect(() => {
		if (!authSession.isLoading && !authSession.canCustomize) {
			void goto(resolve('/desk/settings'), { replaceState: true });
		}
	});

	async function loadPages() {
		loading = true;
		try {
			pages = await pagesNow();
		} catch (err) {
			error = reportError(err, 'The pages could not be loaded.');
		} finally {
			loading = false;
		}
	}

	$effect(() => {
		// Each organization has its own overlays: start again when it changes.
		const org = orgStore.current;
		meta = null;
		selectedRoute = null;
		selectedOverlay = null;
		if (org && authSession.canCustomize) void loadPages();
	});

	async function openPage(route: string, overlay: string | null = null) {
		selectedRoute = route;
		error = '';
		try {
			meta = await pageNow(route);
			selectedOverlay = overlay ?? meta.overlays.find((o) => o.state === 'active')?.id ?? null;
		} catch (err) {
			meta = null;
			error = reportError(err, 'The page could not be loaded.');
		}
	}

	async function refresh() {
		if (selectedRoute) await openPage(selectedRoute, selectedOverlay);
		pages = await pagesNow().catch(() => pages);
	}

	async function addOverlay() {
		if (!meta || !newLabel.trim()) return;
		busy = 'create';
		error = '';
		try {
			const id = await create.mutateAsync({ route: meta.route, label: newLabel.trim() });
			newLabel = '';
			await openPage(meta.route, id);
			pages = await pagesNow().catch(() => pages);
		} catch (err) {
			error =
				err instanceof OverlayRefused
					? err.problems.map((p) => p.message).join(' ')
					: reportError(err, 'The overlay could not be made.');
		} finally {
			busy = null;
		}
	}

	async function download() {
		busy = 'export';
		error = '';
		try {
			const data = await exportOverlays();
			const blob = new Blob([JSON.stringify(data, null, 2)], { type: 'application/json' });
			const url = URL.createObjectURL(blob);
			const link = document.createElement('a');
			link.href = url;
			link.download = 'overlays.json';
			link.click();
			URL.revokeObjectURL(url);
		} catch (err) {
			error = reportError(err, 'The overlays could not be exported.');
		} finally {
			busy = null;
		}
	}

	async function upload(file: File | undefined) {
		if (!file) return;
		busy = 'import';
		error = '';
		notice = '';
		try {
			const data = JSON.parse(await file.text());
			const count = await importMutation.mutateAsync(data);
			notice = `${count} overlay${count === 1 ? '' : 's'} imported and published.`;
			await refresh();
		} catch (err) {
			error =
				err instanceof OverlayRefused
					? `Nothing was imported: ${err.problems
							.slice(0, 5)
							.map((p) => `${p.path}: ${p.message}`)
							.join('; ')}`
					: err instanceof SyntaxError
						? 'That file is not JSON.'
						: reportError(err, 'The overlays could not be imported.');
		} finally {
			busy = null;
			if (importInput) importInput.value = '';
		}
	}
</script>

<section class="space-y-5">
	<div class="flex flex-wrap items-end justify-between gap-3">
		<div class="space-y-1">
			<h2 class="text-lg font-semibold tracking-tight">Customization</h2>
			<p class="max-w-prose text-sm text-muted-foreground">
				Change the columns, order, field names, sections and filters of a plugin's pages for this
				organization or some of its roles. The plugin is not changed, so its upgrades keep your
				changes. What people may see and do is still decided by their roles and the rules.
			</p>
		</div>
		<div class="flex flex-wrap gap-2">
			<Button size="sm" variant="outline" disabled={busy !== null} onclick={download}>
				{busy === 'export' ? 'Exporting…' : 'Export'}
			</Button>
			<Button
				size="sm"
				variant="outline"
				disabled={busy !== null}
				onclick={() => importInput?.click()}
			>
				{busy === 'import' ? 'Importing…' : 'Import'}
			</Button>
			<input
				bind:this={importInput}
				type="file"
				accept="application/json,.json"
				class="hidden"
				aria-label="Import overlays"
				onchange={(event) => upload(event.currentTarget.files?.[0])}
			/>
		</div>
	</div>

	{#if error}
		<p class="text-sm text-destructive" role="alert">{error}</p>
	{/if}
	{#if notice}
		<p class="text-sm text-muted-foreground" role="status">{notice}</p>
	{/if}

	{#if !orgStore.current}
		<div class="space-y-3 rounded-md border border-dashed border-border bg-card p-8 text-center">
			<p class="font-medium">Customization is set per organization</p>
			<p class="text-sm text-muted-foreground">Choose an organization first.</p>
		</div>
	{:else if loading}
		<DetailSkeleton fields={4} label="Loading pages…" />
	{:else}
		<div class="grid gap-5 lg:grid-cols-[16rem_minmax(0,1fr)]">
			<nav aria-label="Pages" class="space-y-2">
				<Input
					class="h-8"
					placeholder="Filter pages"
					aria-label="Filter pages"
					bind:value={filter}
				/>
				<ul class="max-h-[70vh] space-y-0.5 overflow-y-auto">
					{#each shown as page (page.route)}
						<li>
							<button
								type="button"
								class="w-full rounded-sm px-2 py-1.5 text-left text-sm {selectedRoute === page.route
									? 'bg-accent text-accent-foreground'
									: 'hover:bg-muted'}"
								aria-current={selectedRoute === page.route ? 'page' : undefined}
								onclick={() => openPage(page.route)}
							>
								<span class="block truncate font-medium">{page.title}</span>
								<span class="block truncate font-mono text-xs text-muted-foreground">
									{page.route}{#if page.overlays}
										· {page.overlays} overlay{page.overlays === 1 ? '' : 's'}{/if}
								</span>
							</button>
						</li>
					{:else}
						<li class="px-2 text-sm text-muted-foreground">
							{pages.length ? 'No page matches.' : 'No installed plugin has a page with a model.'}
						</li>
					{/each}
				</ul>
			</nav>

			<div class="min-w-0 space-y-4">
				{#if !meta}
					<div class="rounded-md border border-dashed border-border bg-card p-8 text-center">
						<p class="text-sm text-muted-foreground">Choose a page to customize.</p>
					</div>
				{:else}
					<div class="space-y-3 rounded-md border border-border bg-card p-4">
						<div class="flex flex-wrap items-baseline justify-between gap-2">
							<p class="font-semibold">{meta.title}</p>
							<p class="font-mono text-xs text-muted-foreground">
								{meta.route} · {meta.plugin}
								{meta.plugin_version} · {meta.model.name}
							</p>
						</div>
						<p class="text-xs text-muted-foreground">
							Overlays apply in order: those for everyone first, then those for a role the person
							holds. Later ones win where they change the same thing.
						</p>
						<div class="flex flex-wrap gap-2" role="tablist" aria-label="Overlays of this page">
							{#each activeOverlays as overlay (overlay.id)}
								<Button
									size="sm"
									role="tab"
									aria-selected={selectedOverlay === overlay.id}
									variant={selectedOverlay === overlay.id ? 'default' : 'outline'}
									onclick={() => (selectedOverlay = overlay.id)}
								>
									{overlay.label}{overlay.roles.length
										? ` (${overlay.roles.join(', ')})`
										: ''}{overlay.draft ? ' •' : ''}
								</Button>
							{/each}
						</div>
						<form
							class="flex flex-wrap items-end gap-2"
							onsubmit={(event) => {
								event.preventDefault();
								void addOverlay();
							}}
						>
							<div class="space-y-1">
								<Label for="new-overlay" class="text-xs">New overlay</Label>
								<Input
									id="new-overlay"
									class="h-8 w-56 text-sm"
									placeholder="e.g. Sales team layout"
									maxlength={80}
									bind:value={newLabel}
								/>
							</div>
							<Button size="sm" type="submit" disabled={!newLabel.trim() || busy !== null}>
								{busy === 'create' ? 'Adding…' : 'Add'}
							</Button>
						</form>
						{#if archivedOverlays.length}
							<details class="text-xs text-muted-foreground">
								<summary class="cursor-pointer">Archived ({archivedOverlays.length})</summary>
								<ul class="mt-1 flex flex-wrap gap-2">
									{#each archivedOverlays as overlay (overlay.id)}
										<li>
											<Button
												size="sm"
												variant="ghost"
												onclick={() => (selectedOverlay = overlay.id)}>{overlay.label}</Button
											>
										</li>
									{/each}
								</ul>
							</details>
						{/if}
					</div>

					{#if selectedOverlay}
						{#key selectedOverlay}
							<OverlayEditor {meta} overlayId={selectedOverlay} onchanged={refresh} />
						{/key}
					{/if}
				{/if}
			</div>
		</div>
	{/if}
</section>

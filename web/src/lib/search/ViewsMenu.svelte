<script lang="ts">
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import { Button } from '$lib/components/ui/button';
	import { Input } from '$lib/components/ui/input';
	import { NativeSelect, NativeSelectOption } from '$lib/components/ui/native-select';
	import * as Popover from '$lib/components/ui/popover';
	import { authSession } from '$lib/auth/session.svelte';
	import type { PageChrome } from '$lib/pages/pageChrome.svelte';
	import { applyView } from './applyView';
	import { createMutation, useQueryClient } from '@tanstack/svelte-query';
	import { chipsToFilter, chipsToQ } from './filterCodec';
	import {
		audience,
		createView,
		deleteView,
		fetchViews,
		updateView,
		type SavedView
	} from './viewsApi';

	/**
	 * Saved views of the page's list: apply one, save the current search, order and columns as
	 * a view, make one the default, and (with `ui.customize`) share one with a role or everyone.
	 */
	let { chrome }: { chrome: PageChrome } = $props();

	let open = $state(false);
	let views = $state<SavedView[]>([]);
	let defaultId = $state<string | null>(null);
	let loading = $state(false);
	let saving = $state(false);
	let label = $state('');
	let share = $state('private');
	let asDefault = $state(false);
	let error = $state<string | null>(null);

	const mine = $derived(views.filter((view) => view.mine && view.visibility === 'private'));
	const shared = $derived(views.filter((view) => !(view.mine && view.visibility === 'private')));
	const shareChoices = $derived([
		{ value: 'private', label: 'Only me' },
		...(authSession.canCustomize
			? [
					{ value: 'org', label: 'Everyone in the organization' },
					...(authSession.me?.roles ?? []).map((role) => ({
						value: `role:${role}`,
						label: `Role: ${role}`
					}))
				]
			: [])
	]);

	const client = useQueryClient();
	/** Saving, re-defaulting and deleting share one mutation; the model's views are read again after it. */
	const change = createMutation(() => ({
		mutationFn: (work: () => Promise<unknown>) => work(),
		onSettled: () => client.invalidateQueries({ queryKey: ['views'] })
	}));

	async function reload() {
		if (!chrome.model) {
			views = [];
			return;
		}
		loading = true;
		error = null;
		try {
			const model = chrome.model;
			({ views, defaultId } = await client.fetchQuery({
				queryKey: ['views', model],
				queryFn: () => fetchViews(model),
				staleTime: 0
			}));
		} catch (err) {
			error = err instanceof Error ? err.message : 'Could not load views.';
			views = [];
		} finally {
			loading = false;
		}
	}

	$effect(() => {
		if (open) void reload();
	});

	async function save() {
		const name = label.trim();
		if (!chrome.model || !name || saving) return;
		saving = true;
		error = null;
		try {
			const model = chrome.model;
			await change.mutateAsync(() =>
				createView({
					model,
					label: name,
					filter: chipsToFilter(chrome.chips),
					q: chipsToQ(chrome.chips) ?? null,
					group_by: chrome.groupBy,
					order: chrome.order,
					columns: chrome.columns,
					visibility: share,
					is_default: asDefault
				})
			);
			label = '';
			asDefault = false;
			share = 'private';
			await reload();
		} catch (err) {
			error = err instanceof Error ? err.message : 'Could not save.';
		} finally {
			saving = false;
		}
	}

	function apply(view: SavedView) {
		applyView(chrome, view);
		open = false;
	}

	async function toggleDefault(view: SavedView) {
		error = null;
		try {
			await change.mutateAsync(() => updateView(view.id, { is_default: !view.is_default }));
			await reload();
		} catch (err) {
			error = err instanceof Error ? err.message : 'Could not change the default.';
		}
	}

	async function remove(view: SavedView) {
		error = null;
		try {
			await change.mutateAsync(() => deleteView(view.id));
			await reload();
		} catch (err) {
			error = err instanceof Error ? err.message : 'Could not delete.';
		}
	}
</script>

{#snippet row(view: SavedView)}
	<li class="flex items-center gap-1">
		<button
			type="button"
			class="min-w-0 flex-1 truncate rounded-md px-2 py-1.5 text-left text-sm hover:bg-muted"
			onclick={() => apply(view)}
		>
			{view.label}
			{#if view.visibility !== 'private'}
				<span class="text-xs text-muted-foreground">· {audience(view.visibility)}</span>
			{/if}
		</button>
		{#if view.id === defaultId}
			<span class="text-[10px] font-semibold tracking-wider text-primary uppercase">Default</span>
		{/if}
		{#if view.can_edit}
			<Button
				variant="ghost"
				size="icon-xs"
				aria-label={view.is_default
					? `Stop using ${view.label} by default`
					: `Use ${view.label} by default`}
				title={view.is_default ? 'Stop using by default' : 'Use by default'}
				aria-pressed={view.is_default}
				onclick={() => toggleDefault(view)}
			>
				<AppIcon name="star" class={view.is_default ? 'size-3.5 text-primary' : 'size-3.5'} />
			</Button>
			<Button
				variant="ghost"
				size="icon-xs"
				aria-label={`Delete ${view.label}`}
				onclick={() => remove(view)}
			>
				×
			</Button>
		{/if}
	</li>
{/snippet}

{#if chrome.model}
	<Popover.Root bind:open>
		<Popover.Trigger>
			{#snippet child({ props })}
				<Button variant="outline" {...props}>
					<AppIcon name="star" data-icon="inline-start" />
					Views
				</Button>
			{/snippet}
		</Popover.Trigger>
		<Popover.Content class="w-80 space-y-3 p-3" align="end">
			{#if loading}
				<p class="text-xs text-muted-foreground">Loading…</p>
			{:else if views.length === 0}
				<p class="text-xs text-muted-foreground">No saved views yet.</p>
			{:else}
				{#if mine.length}
					<div class="space-y-1">
						<p class="text-xs font-medium text-muted-foreground">My views</p>
						<ul class="max-h-40 space-y-0.5 overflow-y-auto">
							{#each mine as view (view.id)}{@render row(view)}{/each}
						</ul>
					</div>
				{/if}
				{#if shared.length}
					<div class="space-y-1">
						<p class="text-xs font-medium text-muted-foreground">Shared</p>
						<ul class="max-h-40 space-y-0.5 overflow-y-auto">
							{#each shared as view (view.id)}{@render row(view)}{/each}
						</ul>
					</div>
				{/if}
			{/if}
			<div class="space-y-2 border-t border-border pt-2">
				<p class="text-xs text-muted-foreground">Save the current search, order and columns</p>
				<Input
					bind:value={label}
					placeholder="Name"
					aria-label="View name"
					class="h-8"
					maxlength={120}
					onkeydown={(event) => {
						if (event.key === 'Enter') {
							event.preventDefault();
							void save();
						}
					}}
				/>
				{#if shareChoices.length > 1}
					<NativeSelect class="h-8 w-full text-sm" aria-label="Share with" bind:value={share}>
						{#each shareChoices as choice (choice.value)}
							<NativeSelectOption value={choice.value}>{choice.label}</NativeSelectOption>
						{/each}
					</NativeSelect>
				{/if}
				<div class="flex items-center justify-between gap-2">
					<label class="flex items-center gap-2 text-xs text-muted-foreground">
						<input type="checkbox" class="size-4 accent-primary" bind:checked={asDefault} />
						Use by default
					</label>
					<Button size="sm" disabled={saving || !label.trim()} onclick={() => void save()}>
						Save
					</Button>
				</div>
			</div>
			{#if error}
				<p class="text-xs text-destructive" role="alert">{error}</p>
			{/if}
		</Popover.Content>
	</Popover.Root>
{/if}

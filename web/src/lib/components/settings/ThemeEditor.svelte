<script lang="ts">
	import { onDestroy, onMount } from 'svelte';
	import { createMutation, useQueryClient } from '@tanstack/svelte-query';
	import { Button } from '$lib/components/ui/button';
	import { Input } from '$lib/components/ui/input';
	import { Label } from '$lib/components/ui/label';
	import { NativeSelect, NativeSelectOption } from '$lib/components/ui/native-select';
	import { reportError } from '$lib/errors/report';
	import { fromApi, themeStore } from '$lib/theme';
	import { AA_TEXT, contrastRatio, toHex, toRgb } from '$lib/theme/contrast';
	import {
		EditRefused,
		discardDraft,
		fetchThemeEdit,
		previewEdit,
		publishDraft,
		revertTo,
		saveDraft,
		type EditProblem,
		type ThemeEdit,
		type ThemeEditState
	} from '$lib/theme/customizeApi';
	import type { ThemeApiResponse } from '$lib/theme/types';
	import ThemeTokenGroups from './ThemeTokenGroups.svelte';
	import ThemeWindowPreview from './ThemeWindowPreview.svelte';

	/**
	 * Edit the organization's active theme: colours, corner radius, fonts, density, corners, type,
	 * shadows, motion, focus, fields, tables and app colours, kept as a draft, previewed on this
	 * page and in a narrow and a wide window, and published as a version that can be restored later.
	 * The server checks every value with the theme file's own rules.
	 */

	let { onchanged }: { onchanged?: () => void } = $props();

	type Mode = 'light' | 'dark';
	const SCALARS = [
		{ key: 'radius', label: 'Corner radius', hint: 'For example 0.375rem' },
		{ key: 'font_sans', label: 'Body font', hint: 'A font stack, e.g. Inter, sans-serif' },
		{ key: 'font_heading', label: 'Heading font', hint: 'Empty uses the body font' },
		{ key: 'font_mono', label: 'Monospace font', hint: 'For code and figures' }
	] as const;
	const DENSITIES = ['compact', 'comfortable', 'spacious'] as const;

	let edit = $state<ThemeEditState | null>(null);
	let doc = $state<ThemeEdit>({});
	let mode = $state<Mode>('light');
	let filter = $state('');
	let reason = $state('');
	let problems = $state<EditProblem[]>([]);
	let error = $state('');
	let notice = $state('');
	let busy = $state<string | null>(null);
	let previewing = $state(false);
	/** Show the app in a narrow and a wide window, drawn with the draft. */
	let showWindows = $state(false);
	/** The theme the server answered for the last preview. */
	let previewTheme = $state<ThemeApiResponse | null>(null);
	let previewTimer: ReturnType<typeof setTimeout> | undefined;

	const clone = (value: ThemeEdit): ThemeEdit => JSON.parse(JSON.stringify(value ?? {}));
	const saved = $derived(edit ? (edit.draft ?? edit.published) : {});
	const dirty = $derived(JSON.stringify(doc) !== JSON.stringify(saved));
	const hasDraft = $derived(edit?.draft != null);

	const client = useQueryClient();
	/** Save, discard, publish and restore share one mutation; theme queries are fetched again after it. */
	const action = createMutation(() => ({
		mutationFn: (work: () => Promise<string>) => work(),
		onSettled: () => client.invalidateQueries({ queryKey: ['theme'] })
	}));

	async function load() {
		// Fresh every time: the editor works on its own copy of what it reads.
		const loaded = await client.fetchQuery({
			queryKey: ['theme', 'edit'],
			queryFn: fetchThemeEdit,
			staleTime: 0
		});
		edit = loaded;
		doc = clone(loaded.draft ?? loaded.published);
		problems = [];
	}

	onMount(() => {
		load().catch((err) => (error = reportError(err, 'The theme edit could not be loaded.')));
	});

	onDestroy(() => {
		clearTimeout(previewTimer);
		if (previewing) void themeStore.loadFromApi();
	});

	// ---- reading and writing the document -------------------------------------------------

	function baseGroup(group: string): Record<string, unknown> {
		const value = edit?.base?.[group];
		return value && typeof value === 'object' ? (value as Record<string, unknown>) : {};
	}

	function docGroup(group: string): Record<string, unknown> {
		const value = doc[group];
		return value && typeof value === 'object' ? (value as Record<string, unknown>) : {};
	}

	function token(group: Mode, key: string): string {
		return String(docGroup(group)[key] ?? baseGroup(group)[key] ?? '');
	}

	function isEdited(group: string, key?: string): boolean {
		return key === undefined ? doc[group] !== undefined : docGroup(group)[key] !== undefined;
	}

	function setToken(group: Mode, key: string, value: string) {
		doc = { ...doc, [group]: { ...docGroup(group), [key]: value } };
	}

	function resetToken(group: Mode, key: string) {
		const next = { ...docGroup(group) };
		delete next[key];
		const copy = { ...doc };
		if (Object.keys(next).length) copy[group] = next;
		else delete copy[group];
		doc = copy;
	}

	function scalar(key: string): string {
		return String(doc[key] ?? edit?.base?.[key] ?? '');
	}

	function setScalar(key: string, value: string) {
		doc = { ...doc, [key]: value };
	}

	function resetScalar(key: string) {
		const copy = { ...doc };
		delete copy[key];
		doc = copy;
	}

	function problemAt(path: string): string | undefined {
		return problems.find((p) => p.path === path)?.message;
	}

	// ---- colours ------------------------------------------------------------------------

	const paletteKeys = $derived(
		Object.keys(baseGroup(mode)).filter((key) => key.includes(filter.trim().toLowerCase()))
	);

	function swatch(value: string): string {
		const rgb = toRgb(value);
		return rgb ? toHex(rgb) : '#000000';
	}

	/** The colour a `…-foreground` token is drawn on (`primary` for `primary-foreground`). */
	function surfaceOf(key: string): string | null {
		if (key === 'foreground') return 'background';
		if (key.endsWith('-foreground')) return key.slice(0, -'-foreground'.length);
		return null;
	}

	function contrastOf(key: string): number | null {
		const surface = surfaceOf(key);
		if (!surface || !(surface in baseGroup(mode))) return null;
		const fg = toRgb(token(mode, key));
		const bg = toRgb(token(mode, surface));
		return fg && bg ? contrastRatio(fg, bg) : null;
	}

	const lowContrast = $derived(
		(['light', 'dark'] as Mode[]).flatMap((m) =>
			Object.keys(baseGroup(m))
				.filter((key) => surfaceOf(key))
				.filter((key) => {
					const surface = surfaceOf(key)!;
					if (!(surface in baseGroup(m))) return false;
					const fg = toRgb(token(m, key));
					const bg = toRgb(token(m, surface));
					return fg && bg ? contrastRatio(fg, bg) < AA_TEXT : false;
				})
				.map((key) => `${m}: ${key}`)
		)
	);

	// ---- preview --------------------------------------------------------------------------

	async function runPreview() {
		try {
			const answer = await previewEdit(doc);
			previewTheme = answer;
			if (previewing) themeStore.setTheme(fromApi(answer));
			problems = [];
		} catch (err) {
			if (err instanceof EditRefused) problems = err.problems;
			else error = reportError(err, 'The preview failed.');
		}
	}

	$effect(() => {
		if (!previewing && !showWindows) return;
		// Re-run when the document changes while previewing.
		JSON.stringify(doc);
		clearTimeout(previewTimer);
		previewTimer = setTimeout(runPreview, 300);
	});

	async function togglePreview() {
		previewing = !previewing;
		if (!previewing) {
			clearTimeout(previewTimer);
			await themeStore.loadFromApi();
		}
	}

	// ---- actions --------------------------------------------------------------------------

	async function act(name: string, work: () => Promise<string>) {
		busy = name;
		error = '';
		notice = '';
		try {
			notice = await action.mutateAsync(work);
		} catch (err) {
			if (err instanceof EditRefused) {
				problems = err.problems;
				error = 'Some values were refused; they are marked below.';
			} else {
				error = reportError(err, 'That did not work.');
			}
		} finally {
			busy = null;
		}
	}

	const save = () =>
		act('save', async () => {
			await saveDraft(doc);
			await load();
			return 'Draft saved. Nobody else sees it until you publish.';
		});

	const discard = () =>
		act('discard', async () => {
			await discardDraft();
			await load();
			if (previewing) await runPreview();
			return 'Draft discarded.';
		});

	const publish = () =>
		act('publish', async () => {
			if (dirty) await saveDraft(doc);
			const version = await publishDraft(reason.trim());
			reason = '';
			previewing = false;
			showWindows = false;
			await Promise.all([load(), themeStore.loadFromApi()]);
			onchanged?.();
			return `Published as version ${version}.`;
		});

	const restore = (version: number) =>
		act(`restore-${version}`, async () => {
			const next = await revertTo(version);
			previewing = false;
			await Promise.all([load(), themeStore.loadFromApi()]);
			onchanged?.();
			return version === 0
				? `The theme is back to its own values (version ${next}).`
				: `Version ${version} is published again as version ${next}.`;
		});

	function when(date: string | null): string {
		if (!date) return '';
		const parsed = new Date(date.replace(/^d?'|'$/g, ''));
		return Number.isNaN(parsed.getTime()) ? date : parsed.toLocaleString();
	}
</script>

<section class="space-y-5" aria-labelledby="theme-edit-heading">
	<div class="flex flex-wrap items-end justify-between gap-3">
		<div class="space-y-1">
			<h3 id="theme-edit-heading" class="text-base font-semibold">Adjust the theme</h3>
			<p class="text-sm text-muted-foreground">
				{#if edit}
					Changes to <span class="font-medium">{edit.label}</span> for this organization. The theme
					keeps its own values for anything you leave alone{#if edit.version}; version {edit.version}
						is published{/if}.
				{:else}
					Loading…
				{/if}
			</p>
		</div>
		{#if edit}
			<div class="flex flex-wrap gap-2">
				<Button size="sm" variant={previewing ? 'default' : 'outline'} onclick={togglePreview}>
					{previewing ? 'Stop preview' : 'Preview on this page'}
				</Button>
				<Button
					size="sm"
					variant={showWindows ? 'default' : 'outline'}
					aria-pressed={showWindows}
					onclick={() => (showWindows = !showWindows)}
				>
					Window sizes
				</Button>
				<Button size="sm" variant="outline" disabled={!dirty || busy !== null} onclick={save}>
					{busy === 'save' ? 'Saving…' : 'Save draft'}
				</Button>
				<Button size="sm" variant="ghost" disabled={!hasDraft || busy !== null} onclick={discard}>
					Discard draft
				</Button>
			</div>
		{/if}
	</div>

	{#if error}
		<p class="text-sm text-destructive" role="alert">{error}</p>
	{/if}
	{#if notice}
		<p class="text-sm text-muted-foreground" role="status">{notice}</p>
	{/if}

	{#if edit}
		{#if hasDraft || dirty}
			<p class="rounded-sm border border-border bg-muted px-3 py-2 text-xs text-muted-foreground">
				{dirty ? 'You have unsaved changes.' : 'A draft is saved and not yet published.'}
			</p>
		{/if}

		<!-- Colours -->
		<details class="group rounded-md border border-border bg-card" open>
			<summary
				class="flex cursor-pointer list-none items-center justify-between gap-2 px-4 py-3 text-sm font-semibold"
			>
				<span>Colours</span>
				<span class="text-xs font-normal text-muted-foreground">
					{paletteKeys.length} tokens{#if lowContrast.length} · <span class="text-warning-foreground">{lowContrast.length} low contrast</span>{/if}
				</span>
			</summary>
			<div class="space-y-3 border-t border-border p-4">
			<div class="flex flex-wrap items-center gap-3">
				<div
					class="inline-flex rounded-sm border border-border p-0.5"
					role="group"
					aria-label="Palette"
				>
					{#each ['light', 'dark'] as const as m (m)}
						<button
							type="button"
							class="rounded-xs px-3 py-1 text-sm {mode === m
								? 'bg-accent font-medium text-accent-foreground'
								: 'text-muted-foreground'}"
							aria-pressed={mode === m}
							onclick={() => (mode = m)}>{m === 'light' ? 'Light' : 'Dark'}</button
						>
					{/each}
				</div>
				<Input
					class="h-8 max-w-56"
					placeholder="Filter tokens"
					aria-label="Filter colour tokens"
					bind:value={filter}
				/>
				{#if previewing}
					<Button size="sm" variant="ghost" onclick={() => themeStore.setUserMode(mode)}>
						Show {mode} on this page
					</Button>
				{/if}
			</div>
			{#if lowContrast.length}
				<p class="text-xs text-warning-foreground">
					Below {AA_TEXT}:1 contrast (WCAG AA for text): {lowContrast.join(', ')}
				</p>
			{/if}
			<ul class="grid gap-2 sm:grid-cols-2 xl:grid-cols-3">
				{#each paletteKeys as key (key)}
					{@const value = token(mode, key)}
					{@const ratio = contrastOf(key)}
					{@const problem = problemAt(`/${mode}/${key}`)}
					<li class="space-y-1">
						<Label for="token-{mode}-{key}" class="flex items-center justify-between gap-2 text-xs">
							<span class="font-mono">{key}</span>
							{#if ratio !== null}
								<span
									class="tabular-nums {ratio < AA_TEXT
										? 'text-destructive'
										: 'text-muted-foreground'}"
									title="Contrast on {surfaceOf(key)}">{ratio.toFixed(1)}:1</span
								>
							{/if}
						</Label>
						<div class="flex items-center gap-1.5">
							<input
								type="color"
								class="size-8 shrink-0 cursor-pointer rounded-sm border border-border bg-transparent"
								aria-label="Pick {key}"
								value={swatch(value)}
								oninput={(event) => setToken(mode, key, event.currentTarget.value)}
							/>
							<Input
								id="token-{mode}-{key}"
								class="h-8 font-mono text-xs"
								{value}
								aria-invalid={problem ? 'true' : undefined}
								onchange={(event) => setToken(mode, key, event.currentTarget.value)}
							/>
							{#if isEdited(mode, key)}
								<Button
									size="sm"
									variant="ghost"
									class="h-8 px-2 text-xs"
									title="Use the theme's value"
									onclick={() => resetToken(mode, key)}>Reset</Button
								>
							{/if}
						</div>
						{#if problem}
							<p class="text-xs text-destructive">{problem}</p>
						{/if}
					</li>
				{/each}
			</ul>
			</div>
		</details>

		<!-- Shape, type and density -->
		<fieldset class="grid gap-4 rounded-md border border-border bg-card p-4 sm:grid-cols-2">
			<legend class="px-1 text-sm font-semibold">Shape, fonts and density</legend>
			{#each SCALARS as field (field.key)}
				{@const problem = problemAt(`/${field.key}`)}
				<div class="space-y-1">
					<Label for="scalar-{field.key}" class="text-xs">{field.label}</Label>
					<div class="flex items-center gap-1.5">
						<Input
							id="scalar-{field.key}"
							class="h-8 text-sm"
							placeholder={field.hint}
							value={scalar(field.key)}
							aria-invalid={problem ? 'true' : undefined}
							onchange={(event) => setScalar(field.key, event.currentTarget.value)}
						/>
						{#if isEdited(field.key)}
							<Button
								size="sm"
								variant="ghost"
								class="h-8 px-2 text-xs"
								onclick={() => resetScalar(field.key)}>Reset</Button
							>
						{/if}
					</div>
					{#if problem}
						<p class="text-xs text-destructive">{problem}</p>
					{/if}
				</div>
			{/each}
			<div class="space-y-1">
				<Label for="scalar-density" class="text-xs">Density</Label>
				<div class="flex items-center gap-1.5">
					<NativeSelect
						id="scalar-density"
						class="h-8 text-sm"
						value={scalar('density') || 'comfortable'}
						onchange={(event) => setScalar('density', event.currentTarget.value)}
					>
						{#each DENSITIES as density (density)}
							<NativeSelectOption value={density}>{density}</NativeSelectOption>
						{/each}
					</NativeSelect>
					{#if isEdited('density')}
						<Button
							size="sm"
							variant="ghost"
							class="h-8 px-2 text-xs"
							onclick={() => resetScalar('density')}>Reset</Button
						>
					{/if}
				</div>
			</div>
		</fieldset>

		<!-- Corners, type, shadows, motion, focus, fields, tables, app colours -->
		<ThemeTokenGroups bind:doc base={edit.base} {problems} />

		{#if showWindows}
			<fieldset class="space-y-3 rounded-md border border-border bg-card p-4">
				<legend class="px-1 text-sm font-semibold">Narrow and wide windows</legend>
				<p class="text-xs text-muted-foreground">
					The app as it looks with the draft, without publishing it.
				</p>
				<ThemeWindowPreview theme={previewTheme} />
			</fieldset>
		{/if}

		<!-- Publish -->
		<div class="flex flex-wrap items-end gap-3 rounded-md border border-border bg-card p-4">
			<div class="min-w-56 flex-1 space-y-1">
				<Label for="publish-reason" class="text-xs">Reason (kept in the history)</Label>
				<Input id="publish-reason" class="h-8 text-sm" maxlength={500} bind:value={reason} />
			</div>
			<Button disabled={(!dirty && !hasDraft) || busy !== null} onclick={publish}>
				{busy === 'publish' ? 'Publishing…' : 'Publish'}
			</Button>
			{#if edit.version > 0}
				<Button variant="outline" disabled={busy !== null} onclick={() => restore(0)}>
					Back to the theme's values
				</Button>
			{/if}
		</div>

		<!-- History -->
		{#if edit.versions.length}
			<div class="space-y-2">
				<h4 class="text-sm font-semibold">History</h4>
				<ul class="divide-y divide-border rounded-md border border-border bg-card text-sm">
					{#each edit.versions as row (row.version)}
						<li class="flex flex-wrap items-center justify-between gap-2 px-3 py-2">
							<div class="min-w-0">
								<span class="font-medium">Version {row.version}</span>
								<span class="text-muted-foreground">
									· {row.action} · {when(row.date)}{#if row.reason}
										· {row.reason}{/if}
								</span>
							</div>
							{#if row.version === edit.version}
								<span class="text-xs font-semibold tracking-widest text-primary uppercase"
									>Live</span
								>
							{:else}
								<Button
									size="sm"
									variant="outline"
									disabled={busy !== null}
									onclick={() => restore(row.version)}
								>
									{busy === `restore-${row.version}` ? 'Restoring…' : 'Restore'}
								</Button>
							{/if}
						</li>
					{/each}
				</ul>
			</div>
		{/if}
	{/if}
</section>

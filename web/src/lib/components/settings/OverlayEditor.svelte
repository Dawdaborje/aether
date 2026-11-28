<script lang="ts">
	import { onDestroy } from 'svelte';
	import { createMutation, useQueryClient } from '@tanstack/svelte-query';
	import { Button } from '$lib/components/ui/button';
	import { Checkbox } from '$lib/components/ui/checkbox';
	import { Input } from '$lib/components/ui/input';
	import { Label } from '$lib/components/ui/label';
	import { NativeSelect, NativeSelectOption } from '$lib/components/ui/native-select';
	import { confirmAction } from '$lib/components/dialogs/confirm.svelte';
	import { reportError } from '$lib/errors/report';
	import {
		DEFAULTABLE,
		FieldIndex,
		defaultValue,
		fromDocument,
		move,
		opOfProblem,
		summarize,
		toDocument,
		type OverlayChoices,
		type TreeSummary
	} from '$lib/customize/overlayDoc';
	import {
		OverlayRefused,
		archiveOverlay,
		discardOverlayDraft,
		fetchOverlay,
		previewOverlay,
		publishOverlay,
		revertOverlay,
		updateOverlay,
		type Overlay,
		type OverlayProblem,
		type PageMetadata
	} from '$lib/customize/overlaysApi';

	/**
	 * Edit one overlay of a page with structured controls: list columns, the default order, field
	 * labels and visibility, form sections and list filters. Every choice becomes an operation the
	 * server checks against the page and its model; nothing here writes markup, styles or code.
	 */

	let {
		meta,
		overlayId,
		onchanged
	}: { meta: PageMetadata; overlayId: string; onchanged?: () => void } = $props();

	const index = $derived(new FieldIndex(meta.model.fields));
	/** Fields the page shows, list and form, in order and without repeats. */
	const pageFields = $derived([...new Set([...meta.columns, ...meta.form_fields])]);
	const sortable = $derived(meta.model.fields.filter((f) => f.sortable));
	const filterable = $derived(meta.model.fields.filter((f) => f.groupable));
	/** Form fields a default can be given for. */
	const defaultable = $derived(
		meta.form_fields
			.map((name) => index.field(name))
			.filter(
				(f): f is NonNullable<typeof f> => !!f && !f.read_only && DEFAULTABLE.includes(f.type)
			)
	);

	function setDefault(field: string, raw: string) {
		if (!choices) return;
		const next = { ...choices.defaults };
		const value = defaultValue(index.field(field), raw);
		if (value === '') delete next[field];
		else next[field] = value;
		choices.defaults = next;
	}
	const can = (operation: string) => meta.operations.includes(operation);

	let overlay = $state<Overlay | null>(null);
	let choices = $state<OverlayChoices | null>(null);
	let label = $state('');
	let roles = $state<string[]>([]);
	let reason = $state('');
	let problems = $state<OverlayProblem[]>([]);
	let error = $state('');
	let notice = $state('');
	let busy = $state<string | null>(null);
	let previewRole = $state('');
	let preview = $state<TreeSummary | null>(null);
	let skipped = $state<string[]>([]);
	let previewTimer: ReturnType<typeof setTimeout> | undefined;

	const document = $derived(choices ? toDocument(choices, index) : { ops: [] });
	const savedDocument = $derived(overlay?.draft ?? overlay?.published ?? { ops: [] });
	const dirty = $derived(
		!!overlay &&
			(JSON.stringify(document.ops) !== JSON.stringify(savedDocument.ops ?? []) ||
				label !== overlay.label ||
				JSON.stringify(roles) !== JSON.stringify(overlay.roles))
	);
	const hasDraft = $derived(overlay?.draft != null);
	const archived = $derived(overlay?.state === 'archived');

	const client = useQueryClient();
	/** Save, publish, restore and archive share one mutation; overlay lists are fetched again after it. */
	const action = createMutation(() => ({
		mutationFn: (work: () => Promise<string>) => work(),
		onSettled: () => client.invalidateQueries({ queryKey: ['overlays'] })
	}));

	async function load() {
		// Fresh every time: the editor works on its own copy of what it reads.
		const loaded = await client.fetchQuery({
			queryKey: ['overlays', overlayId],
			queryFn: () => fetchOverlay(overlayId),
			staleTime: 0
		});
		overlay = loaded;
		label = loaded.label;
		roles = [...loaded.roles];
		choices = fromDocument(loaded.draft ?? loaded.published, new FieldIndex(meta.model.fields));
		problems = [];
	}

	$effect(() => {
		void overlayId;
		overlay = null;
		choices = null;
		preview = null;
		load().catch((err) => (error = reportError(err, 'The overlay could not be loaded.')));
	});

	onDestroy(() => clearTimeout(previewTimer));

	// ---- preview --------------------------------------------------------------------------

	async function runPreview() {
		if (!overlay) return;
		try {
			const answer = await previewOverlay(overlay.id, document, previewRole || null);
			preview = summarize(answer.page, index);
			skipped = answer.skipped;
			problems = [];
		} catch (err) {
			if (err instanceof OverlayRefused) problems = err.problems;
			else error = reportError(err, 'The preview failed.');
		}
	}

	$effect(() => {
		JSON.stringify(document);
		void previewRole;
		if (!overlay) return;
		clearTimeout(previewTimer);
		previewTimer = setTimeout(runPreview, 350);
	});

	// ---- choices --------------------------------------------------------------------------

	function startColumns() {
		if (!choices) return;
		choices.columns = meta.columns.map((field) => ({ field, label: '', visible: true }));
	}

	function addColumn(field: string) {
		if (!choices?.columns || !field || choices.columns.some((c) => c.field === field)) return;
		choices.columns = [...choices.columns, { field, label: '', visible: true }];
	}

	function setVisibility(field: string, value: string) {
		if (!choices) return;
		const next = { ...choices.visibility };
		if (value === 'hide' || value === 'show') next[field] = value;
		else delete next[field];
		choices.visibility = next;
	}

	function setLabel(field: string, value: string) {
		if (!choices) return;
		const next = { ...choices.labels };
		if (value.trim()) next[field] = value;
		else delete next[field];
		choices.labels = next;
	}

	function startSections() {
		if (!choices) return;
		choices.sections = [{ label: 'Main', fields: [...meta.form_fields] }];
	}

	const placed = $derived(new Set(choices?.sections?.flatMap((s) => s.fields) ?? []));
	const unplaced = $derived(meta.form_fields.filter((field) => !placed.has(field)));

	function addToSection(sectionIndex: number, field: string) {
		if (!choices?.sections || !field) return;
		choices.sections[sectionIndex].fields = [...choices.sections[sectionIndex].fields, field];
	}

	function removeFromSection(sectionIndex: number, field: string) {
		if (!choices?.sections) return;
		const section = choices.sections[sectionIndex];
		section.fields = section.fields.filter((f) => f !== field);
	}

	function moveInSection(sectionIndex: number, fieldIndex: number, delta: number) {
		if (!choices?.sections) return;
		const section = choices.sections[sectionIndex];
		section.fields = move(section.fields, fieldIndex, delta);
	}

	function toggleRole(role: string, on: boolean) {
		roles = on ? [...new Set([...roles, role])] : roles.filter((r) => r !== role);
	}

	/** Problems for one kind of op, with the editor's own wording of where. */
	function problemsFor(op: string): string[] {
		return problems
			.filter((problem) => opOfProblem(problem.path, document) === op)
			.map((problem) => problem.message);
	}
	const otherProblems = $derived(
		problems.filter((problem) => !opOfProblem(problem.path, document)).map((p) => p.message)
	);

	// ---- actions --------------------------------------------------------------------------

	async function act(name: string, work: () => Promise<string>) {
		busy = name;
		error = '';
		notice = '';
		try {
			notice = await action.mutateAsync(work);
		} catch (err) {
			if (err instanceof OverlayRefused) {
				problems = err.problems;
				error = 'Some changes were refused; they are marked below.';
			} else {
				error = reportError(err, 'That did not work.');
			}
		} finally {
			busy = null;
		}
	}

	const saveDraft = () =>
		act('save', async () => {
			await updateOverlay(overlayId, { label, roles, document });
			await load();
			onchanged?.();
			return 'Draft saved. Nobody sees it until you publish.';
		});

	const discard = () =>
		act('discard', async () => {
			await discardOverlayDraft(overlayId);
			await load();
			return 'Draft discarded.';
		});

	const publish = () =>
		act('publish', async () => {
			await updateOverlay(overlayId, { label, roles, document });
			const version = await publishOverlay(overlayId, reason.trim());
			reason = '';
			await load();
			onchanged?.();
			return `Published as version ${version}. Open pages pick it up straight away.`;
		});

	const restore = (version: number) =>
		act(`restore-${version}`, async () => {
			const next = await revertOverlay(overlayId, version);
			await load();
			onchanged?.();
			return version === 0
				? `The page is back to the plugins' layout for this overlay (version ${next}).`
				: `Version ${version} is published again as version ${next}.`;
		});

	async function archive() {
		const sure = await confirmAction({
			title: `Archive “${overlay?.label}”?`,
			description:
				'The page stops using it straight away. It stays in the history and can be restored.',
			confirmLabel: 'Archive',
			destructive: true
		});
		if (!sure) return;
		await act('archive', async () => {
			await archiveOverlay(overlayId, reason.trim());
			await load();
			onchanged?.();
			return 'Archived.';
		});
	}

	function when(date: string | null): string {
		if (!date) return '';
		const parsed = new Date(date.replace(/^d?'|'$/g, ''));
		return Number.isNaN(parsed.getTime()) ? date : parsed.toLocaleString();
	}
</script>

{#snippet refusals(op: string)}
	{#each problemsFor(op) as message, i (i)}
		<p class="text-xs text-destructive">{message}</p>
	{/each}
{/snippet}

<section class="space-y-5" aria-labelledby="overlay-heading">
	{#if !overlay || !choices}
		<p class="text-sm text-muted-foreground">Loading…</p>
	{:else}
		<div class="flex flex-wrap items-end justify-between gap-3">
			<div class="space-y-1">
				<h3 id="overlay-heading" class="text-base font-semibold">{overlay.label}</h3>
				<p class="text-sm text-muted-foreground">
					{#if archived}Archived.{:else if overlay.version}Version {overlay.version} is published.{:else}Not
						published yet.{/if}
					{roles.length ? `For ${roles.join(', ')}.` : 'For everyone in the organization.'}
				</p>
			</div>
			{#if !archived}
				<div class="flex flex-wrap gap-2">
					<Button
						size="sm"
						variant="outline"
						disabled={!dirty || busy !== null}
						onclick={saveDraft}
					>
						{busy === 'save' ? 'Saving…' : 'Save draft'}
					</Button>
					<Button size="sm" variant="ghost" disabled={!hasDraft || busy !== null} onclick={discard}>
						Discard draft
					</Button>
					<Button size="sm" variant="ghost" disabled={busy !== null} onclick={archive}>
						Archive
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
		{#each otherProblems as message, i (i)}
			<p class="text-sm text-destructive">{message}</p>
		{/each}

		<div class="grid gap-5 xl:grid-cols-[minmax(0,1fr)_22rem]">
			<div class="space-y-4">
				<!-- Name and audience -->
				<fieldset class="grid gap-4 rounded-md border border-border bg-card p-4 sm:grid-cols-2">
					<legend class="px-1 text-sm font-semibold">Name and audience</legend>
					<div class="space-y-1">
						<Label for="overlay-label" class="text-xs">Name</Label>
						<Input
							id="overlay-label"
							class="h-8 text-sm"
							maxlength={80}
							disabled={archived}
							bind:value={label}
						/>
					</div>
					<div class="space-y-1">
						<span class="text-xs font-medium">Roles (none: everyone)</span>
						<div class="flex max-h-32 flex-wrap gap-x-4 gap-y-1 overflow-y-auto">
							{#each meta.roles as role (role)}
								<label class="flex items-center gap-1.5 text-sm">
									<Checkbox
										checked={roles.includes(role)}
										disabled={archived}
										onCheckedChange={(checked) => toggleRole(role, checked === true)}
									/>
									<span class="font-mono text-xs">{role}</span>
								</label>
							{/each}
						</div>
					</div>
				</fieldset>

				{#if can('list_columns')}
					<!-- Columns -->
					<fieldset class="space-y-3 rounded-md border border-border bg-card p-4">
						<legend class="px-1 text-sm font-semibold">List columns</legend>
						{#if !choices.columns}
							<p class="text-sm text-muted-foreground">
								The list shows the plugin's columns. Change their order, names and which are shown.
							</p>
							<Button size="sm" variant="outline" disabled={archived} onclick={startColumns}>
								Arrange columns
							</Button>
						{:else}
							<ul class="divide-y divide-border rounded-sm border border-border">
								{#each choices.columns as column, i (column.field)}
									<li class="flex flex-wrap items-center gap-2 px-2 py-1.5">
										<Checkbox
											aria-label="Show {index.label(column.field)}"
											checked={column.visible}
											onCheckedChange={(checked) => (column.visible = checked === true)}
										/>
										<span class="w-40 truncate text-sm">{index.label(column.field)}</span>
										<Input
											class="h-7 max-w-48 text-xs"
											placeholder="Heading (optional)"
											maxlength={80}
											aria-label="Heading for {index.label(column.field)}"
											bind:value={column.label}
										/>
										<span class="ml-auto flex gap-1">
											<Button
												size="sm"
												variant="ghost"
												class="h-7 px-2"
												disabled={i === 0}
												aria-label="Move up"
												onclick={() => (choices!.columns = move(choices!.columns!, i, -1))}
												>↑</Button
											>
											<Button
												size="sm"
												variant="ghost"
												class="h-7 px-2"
												disabled={i === choices.columns.length - 1}
												aria-label="Move down"
												onclick={() => (choices!.columns = move(choices!.columns!, i, 1))}>↓</Button
											>
										</span>
									</li>
								{/each}
							</ul>
							<div class="flex flex-wrap items-center gap-2">
								<NativeSelect
									class="h-8 text-sm"
									aria-label="Add a column"
									value=""
									onchange={(event) => {
										addColumn(event.currentTarget.value);
										event.currentTarget.value = '';
									}}
								>
									<NativeSelectOption value="">Add a column…</NativeSelectOption>
									{#each meta.model.fields.filter((f) => !choices!.columns!.some((c) => c.field === f.name)) as f (f.name)}
										<NativeSelectOption value={f.name}>{index.label(f.name)}</NativeSelectOption>
									{/each}
								</NativeSelect>
								<Button size="sm" variant="ghost" onclick={() => (choices!.columns = null)}>
									Use the plugin's columns
								</Button>
							</div>
							<p class="text-xs text-muted-foreground">
								Columns a plugin adds later appear at the end.
							</p>
						{/if}
						{@render refusals('list_columns')}
					</fieldset>
				{/if}

				{#if can('list_sort')}
					<!-- Order -->
					<fieldset
						class="flex flex-wrap items-end gap-3 rounded-md border border-border bg-card p-4"
					>
						<legend class="px-1 text-sm font-semibold">Default order</legend>
						<div class="space-y-1">
							<Label for="overlay-sort" class="text-xs">Field</Label>
							<NativeSelect
								id="overlay-sort"
								class="h-8 text-sm"
								disabled={archived}
								value={choices.sort?.field ?? ''}
								onchange={(event) => {
									const field = event.currentTarget.value;
									choices!.sort = field
										? { field, direction: choices!.sort?.direction ?? 'asc' }
										: null;
								}}
							>
								<NativeSelectOption value="">The plugin's order</NativeSelectOption>
								{#each sortable as f (f.name)}
									<NativeSelectOption value={f.name}>{index.label(f.name)}</NativeSelectOption>
								{/each}
							</NativeSelect>
						</div>
						{#if choices.sort}
							<div class="space-y-1">
								<Label for="overlay-direction" class="text-xs">Direction</Label>
								<NativeSelect
									id="overlay-direction"
									class="h-8 text-sm"
									value={choices.sort.direction}
									onchange={(event) =>
										(choices!.sort!.direction =
											event.currentTarget.value === 'desc' ? 'desc' : 'asc')}
								>
									<NativeSelectOption value="asc">Ascending</NativeSelectOption>
									<NativeSelectOption value="desc">Descending</NativeSelectOption>
								</NativeSelect>
							</div>
						{/if}
						{@render refusals('list_sort')}
					</fieldset>
				{/if}

				{#if can('list_group')}
					<!-- Grouping -->
					<fieldset class="space-y-2 rounded-md border border-border bg-card p-4">
						<legend class="px-1 text-sm font-semibold">Default grouping</legend>
						<NativeSelect
							class="h-8 text-sm"
							aria-label="Group the list by"
							disabled={archived}
							value={choices.group ?? ''}
							onchange={(event) => (choices!.group = event.currentTarget.value || null)}
						>
							<NativeSelectOption value="">Not grouped</NativeSelectOption>
							{#each filterable as f (f.name)}
								<NativeSelectOption value={f.name}>{index.label(f.name)}</NativeSelectOption>
							{/each}
						</NativeSelect>
						<p class="text-xs text-muted-foreground">
							The list opens grouped this way unless the person's saved view says otherwise; they
							can turn it off in the Group menu.
						</p>
						{@render refusals('list_group')}
					</fieldset>
				{/if}

				<!-- Labels and visibility -->
				<fieldset class="space-y-3 rounded-md border border-border bg-card p-4">
					<legend class="px-1 text-sm font-semibold">Field names and visibility</legend>
					<p class="text-xs text-muted-foreground">
						Hiding takes a field off this page only; who may read or change it is still set by the
						rules.
					</p>
					<ul class="divide-y divide-border rounded-sm border border-border">
						{#each pageFields as field (field)}
							{@const info = index.field(field)}
							<li class="flex flex-wrap items-center gap-2 px-2 py-1.5">
								<span class="w-40 truncate text-sm" title={field}>{index.label(field)}</span>
								<Input
									class="h-7 max-w-56 text-xs"
									placeholder="New name (optional)"
									maxlength={80}
									disabled={archived}
									aria-label="New name for {index.label(field)}"
									value={choices.labels[field] ?? ''}
									onchange={(event) => setLabel(field, event.currentTarget.value)}
								/>
								<NativeSelect
									class="ml-auto h-7 text-xs"
									aria-label="Visibility of {index.label(field)}"
									disabled={archived}
									value={choices.visibility[field] ?? ''}
									onchange={(event) => setVisibility(field, event.currentTarget.value)}
								>
									<NativeSelectOption value="">As the page has it</NativeSelectOption>
									<NativeSelectOption
										value="hide"
										disabled={!!info?.required &&
											!info.has_default &&
											meta.form_fields.includes(field)}>Hide</NativeSelectOption
									>
									<NativeSelectOption value="show">Show (undo an earlier hide)</NativeSelectOption>
								</NativeSelect>
							</li>
						{/each}
					</ul>
					{@render refusals('set_label')}
					{@render refusals('hide')}
					{@render refusals('show')}
				</fieldset>

				{#if can('form_sections')}
					<!-- Sections -->
					<fieldset class="space-y-3 rounded-md border border-border bg-card p-4">
						<legend class="px-1 text-sm font-semibold">Form sections</legend>
						{#if !choices.sections}
							<p class="text-sm text-muted-foreground">
								The form keeps the plugin's layout. Group its fields into your own sections instead.
							</p>
							<Button size="sm" variant="outline" disabled={archived} onclick={startSections}>
								Arrange in sections
							</Button>
						{:else}
							{#each choices.sections as section, s (s)}
								<div class="space-y-2 rounded-sm border border-border p-3">
									<div class="flex items-center gap-2">
										<Input
											class="h-8 max-w-64 text-sm"
											maxlength={80}
											aria-label="Section name"
											bind:value={section.label}
										/>
										<span class="ml-auto flex gap-1">
											<Button
												size="sm"
												variant="ghost"
												class="h-7 px-2"
												disabled={s === 0}
												aria-label="Move section up"
												onclick={() => (choices!.sections = move(choices!.sections!, s, -1))}
												>↑</Button
											>
											<Button
												size="sm"
												variant="ghost"
												class="h-7 px-2"
												aria-label="Remove section"
												onclick={() =>
													(choices!.sections = choices!.sections!.filter((_, i) => i !== s))}
												>Remove</Button
											>
										</span>
									</div>
									<ul class="space-y-1">
										{#each section.fields as field, f (field)}
											<li class="flex items-center gap-2 text-sm">
												<span class="flex-1 truncate">{index.label(field)}</span>
												<Button
													size="sm"
													variant="ghost"
													class="h-6 px-2"
													disabled={f === 0}
													aria-label="Move up"
													onclick={() => moveInSection(s, f, -1)}>↑</Button
												>
												<Button
													size="sm"
													variant="ghost"
													class="h-6 px-2"
													disabled={f === section.fields.length - 1}
													aria-label="Move down"
													onclick={() => moveInSection(s, f, 1)}>↓</Button
												>
												<Button
													size="sm"
													variant="ghost"
													class="h-6 px-2"
													aria-label="Take out of section"
													onclick={() => removeFromSection(s, field)}>×</Button
												>
											</li>
										{/each}
									</ul>
									{#if unplaced.length}
										<NativeSelect
											class="h-7 text-xs"
											aria-label="Add a field to {section.label}"
											value=""
											onchange={(event) => {
												addToSection(s, event.currentTarget.value);
												event.currentTarget.value = '';
											}}
										>
											<NativeSelectOption value="">Add a field…</NativeSelectOption>
											{#each unplaced as field (field)}
												<NativeSelectOption value={field}>{index.label(field)}</NativeSelectOption>
											{/each}
										</NativeSelect>
									{/if}
								</div>
							{/each}
							<div class="flex flex-wrap gap-2">
								<Button
									size="sm"
									variant="outline"
									onclick={() =>
										(choices!.sections = [
											...choices!.sections!,
											{ label: 'New section', fields: [] }
										])}
								>
									Add a section
								</Button>
								<Button size="sm" variant="ghost" onclick={() => (choices!.sections = null)}>
									Use the plugin's layout
								</Button>
							</div>
							<p class="text-xs text-muted-foreground">
								Fields left out of every section stay where the plugin put them.
							</p>
						{/if}
						{@render refusals('form_sections')}
					</fieldset>
				{/if}

				{#if can('set_default') && defaultable.length}
					<!-- Defaults -->
					<fieldset class="space-y-3 rounded-md border border-border bg-card p-4">
						<legend class="px-1 text-sm font-semibold">Defaults for new records</legend>
						<p class="text-xs text-muted-foreground">
							Filled in on the form when someone creates a record and the field is empty. Dates take
							YYYY-MM-DD or today.
						</p>
						<ul class="grid gap-2 sm:grid-cols-2">
							{#each defaultable as f (f.name)}
								{@const current = choices.defaults[f.name]}
								<li class="flex items-center gap-2">
									<span class="w-36 truncate text-sm">{index.label(f.name)}</span>
									{#if f.type === 'select' && f.options?.length}
										<NativeSelect
											class="h-7 text-xs"
											aria-label="Default for {index.label(f.name)}"
											disabled={archived}
											value={current === undefined ? '' : String(current)}
											onchange={(event) => setDefault(f.name, event.currentTarget.value)}
										>
											<NativeSelectOption value="">No default</NativeSelectOption>
											{#each f.options as option (option)}
												<NativeSelectOption value={option}>{option}</NativeSelectOption>
											{/each}
										</NativeSelect>
									{:else if f.type === 'bool' || f.type === 'boolean'}
										<NativeSelect
											class="h-7 text-xs"
											aria-label="Default for {index.label(f.name)}"
											disabled={archived}
											value={current === undefined ? '' : String(current)}
											onchange={(event) => setDefault(f.name, event.currentTarget.value)}
										>
											<NativeSelectOption value="">No default</NativeSelectOption>
											<NativeSelectOption value="true">Yes</NativeSelectOption>
											<NativeSelectOption value="false">No</NativeSelectOption>
										</NativeSelect>
									{:else}
										<Input
											class="h-7 text-xs"
											aria-label="Default for {index.label(f.name)}"
											maxlength={200}
											disabled={archived}
											placeholder={f.type === 'date' ? 'YYYY-MM-DD or today' : 'No default'}
											value={current === undefined ? '' : String(current)}
											onchange={(event) => setDefault(f.name, event.currentTarget.value)}
										/>
									{/if}
								</li>
							{/each}
						</ul>
						{@render refusals('set_default')}
					</fieldset>
				{/if}

				{#if can('add_filter')}
					<!-- Filters -->
					<fieldset class="space-y-3 rounded-md border border-border bg-card p-4">
						<legend class="px-1 text-sm font-semibold">Extra filters</legend>
						{#each choices.filters as filter, i (i)}
							<div class="flex flex-wrap items-center gap-2">
								<NativeSelect
									class="h-8 text-sm"
									aria-label="Filter field"
									bind:value={filter.field}
								>
									{#each filterable as f (f.name)}
										<NativeSelectOption value={f.name}>{index.label(f.name)}</NativeSelectOption>
									{/each}
								</NativeSelect>
								<Input
									class="h-8 max-w-40 text-sm"
									placeholder="Label"
									maxlength={80}
									aria-label="Filter label"
									bind:value={filter.label}
								/>
								<Input
									class="h-8 max-w-64 font-mono text-xs"
									placeholder="Options: draft,posted or Active=true"
									maxlength={200}
									aria-label="Filter options"
									bind:value={filter.options}
								/>
								<Button
									size="sm"
									variant="ghost"
									onclick={() => (choices!.filters = choices!.filters.filter((_, j) => j !== i))}
									>Remove</Button
								>
							</div>
						{/each}
						{#if filterable.length && !archived}
							<Button
								size="sm"
								variant="outline"
								onclick={() =>
									(choices!.filters = [
										...choices!.filters,
										{ field: filterable[0].name, label: '', options: '' }
									])}>Add a filter</Button
							>
						{/if}
						{@render refusals('add_filter')}
					</fieldset>
				{/if}

				{#if choices.other.length}
					<p
						class="rounded-sm border border-border bg-muted px-3 py-2 text-xs text-muted-foreground"
					>
						{choices.other.length} more change{choices.other.length === 1 ? '' : 's'} (for example with
						conditions) came from an import or the API; they are kept as they are.
					</p>
				{/if}

				<!-- Publish -->
				{#if !archived}
					<div class="flex flex-wrap items-end gap-3 rounded-md border border-border bg-card p-4">
						<div class="min-w-56 flex-1 space-y-1">
							<Label for="overlay-reason" class="text-xs">Reason (kept in the history)</Label>
							<Input id="overlay-reason" class="h-8 text-sm" maxlength={500} bind:value={reason} />
						</div>
						<Button disabled={(!dirty && !hasDraft) || busy !== null} onclick={publish}>
							{busy === 'publish' ? 'Publishing…' : 'Publish'}
						</Button>
						{#if overlay.version > 0}
							<Button variant="outline" disabled={busy !== null} onclick={() => restore(0)}>
								Publish with no changes
							</Button>
						{/if}
					</div>
				{/if}

				<!-- History -->
				{#if overlay.versions?.length}
					<div class="space-y-2">
						<h4 class="text-sm font-semibold">History</h4>
						<ul class="divide-y divide-border rounded-md border border-border bg-card text-sm">
							{#each overlay.versions as row (row.version)}
								<li class="flex flex-wrap items-center justify-between gap-2 px-3 py-2">
									<div class="min-w-0">
										<span class="font-medium">Version {row.version}</span>
										<span class="text-muted-foreground">
											· {row.action} · {when(row.date)}{#if row.reason}
												· {row.reason}{/if}
										</span>
									</div>
									{#if row.version === overlay.version && !archived}
										<span class="text-xs font-semibold tracking-widest text-primary uppercase"
											>Live</span
										>
									{:else if row.action !== 'archive'}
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
			</div>

			<!-- Preview -->
			<aside class="space-y-3 xl:sticky xl:top-20 xl:self-start" aria-label="Preview">
				<div class="space-y-1">
					<Label for="preview-role" class="text-xs">Preview as</Label>
					<NativeSelect id="preview-role" class="h-8 text-sm" bind:value={previewRole}>
						<NativeSelectOption value="">Someone with no role</NativeSelectOption>
						{#each meta.roles as role (role)}
							<NativeSelectOption value={role}>{role}</NativeSelectOption>
						{/each}
					</NativeSelect>
				</div>
				{#if preview}
					<div class="space-y-3 rounded-md border border-border bg-card p-3 text-sm">
						{#if meta.has_list}
							<div class="space-y-1">
								<p class="text-xs font-semibold tracking-wide text-muted-foreground uppercase">
									List
								</p>
								<div class="flex flex-wrap gap-1">
									{#each preview.columns as column (column.field)}
										<span class="rounded-xs border border-border bg-muted px-1.5 py-0.5 text-xs"
											>{column.label}</span
										>
									{:else}
										<span class="text-xs text-muted-foreground">No columns</span>
									{/each}
								</div>
								{#if preview.order}
									<p class="text-xs text-muted-foreground">
										Ordered by {preview.order.replace(/^-/, '')}{preview.order.startsWith('-')
											? ', descending'
											: ''}
									</p>
								{/if}
								{#if preview.filters.length}
									<p class="text-xs text-muted-foreground">
										Filters: {preview.filters.join(', ')}
									</p>
								{/if}
							</div>
						{/if}
						{#if meta.has_form}
							<div class="space-y-2">
								<p class="text-xs font-semibold tracking-wide text-muted-foreground uppercase">
									Form
								</p>
								{#each preview.groups as group, g (g)}
									<div>
										{#if group.title}<p class="text-xs font-medium">{group.title}</p>{/if}
										<p class="text-xs text-muted-foreground">
											{group.fields.map((f) => f.label).join(' · ') || '—'}
										</p>
									</div>
								{/each}
							</div>
						{/if}
						{#if skipped.length}
							<p class="text-xs text-warning-foreground">
								Skipped: {skipped.join('; ')}
							</p>
						{/if}
					</div>
				{:else}
					<p class="text-xs text-muted-foreground">Building the preview…</p>
				{/if}
			</aside>
		</div>
	{/if}
</section>

<script lang="ts">
	import { onMount, tick, type Component } from 'svelte';
	import { goto } from '$app/navigation';
	import { navHref } from '$lib/components/layout/nav';
	import { Button } from '$lib/components/ui/button';
	import { Checkbox } from '$lib/components/ui/checkbox';
	import { Input } from '$lib/components/ui/input';
	import { NativeSelect, NativeSelectOption } from '$lib/components/ui/native-select';
	import { SearchPicker } from '$lib/components/ui/search-picker';
	import { Textarea } from '$lib/components/ui/textarea';
	import type { PageNode } from '$lib/dsl/types';
	import {
		layout,
		move,
		remove,
		setValue,
		toChain,
		type FlowData,
		type FlowField,
		type FlowNode,
		type FlowResult
	} from '$lib/flow/chain';
	import { getPageState, text } from '$lib/pages/pageContext.svelte';

	/**
	 * `<flow source="f" save="f" test="f"/>`: steps drawn as a column on a canvas, each with a small form. `source`
	 * gets the page's values (and `chain`, `add`) and answers a `FlowData`; `save` and `test` get `chain` and answer
	 * a `FlowResult`. What the steps mean is the plugin's business.
	 */
	let { node }: { node: PageNode } = $props();

	const page = getPageState();
	const uid = $props.id();

	let title = $state('');
	let notice = $state('');
	let readOnly = $state(false);
	let palette = $state<FlowData['palette']>([]);
	let steps = $state.raw<FlowNode[]>([]);
	let selected = $state<string | null>(null);
	let errors = $state.raw<NonNullable<FlowResult['errors']>>([]);
	let report = $state.raw<string[]>([]);
	let message = $state('');
	let busy = $state(false);
	let panel = $state<HTMLElement>();
	let Canvas = $state.raw<Component<{ nodes: unknown[]; edges: unknown[] }>>();

	const open = $derived(steps.find((step) => step.id === selected));
	const errorOf = (id: string | null) => errors.filter((e) => e.node === id).map((e) => e.message);
	const drawn = $derived.by(() => {
		const { nodes, edges } = layout(steps);
		return {
			edges,
			nodes: nodes.map((n) => ({
				...n,
				data: { ...n.data, error: errorOf(n.id)[0], selected: n.id === selected, pick }
			}))
		};
	});

	/** A field changed while the source was being asked: its answer is out of date. */
	let stale = false;

	async function ask(add?: string): Promise<void> {
		const fn = text(node.source);
		if (!page || !fn) return;
		if (busy) {
			stale = true;
			return;
		}
		busy = true;
		const payload: Record<string, unknown> = { ...page.args };
		if (steps.length) payload.chain = toChain(steps);
		if (add) payload.add = add;
		const result = await page.call(fn, payload);
		busy = false;
		if (stale) {
			stale = false;
			return ask(add);
		}
		if (!result.ok) return;
		const data = result.data as FlowData;
		const before = new Set(steps.map((step) => step.id));
		title = data.title;
		notice = data.notice ?? '';
		readOnly = data.read_only;
		palette = data.palette;
		steps = data.nodes;
		if (add) {
			const added = data.nodes.find((step) => !before.has(step.id));
			if (added) await pick(added.id);
		}
	}

	async function send(which: unknown) {
		const fn = text(which);
		if (!page || !fn || busy) return;
		busy = true;
		errors = [];
		report = [];
		message = '';
		const result = await page.call(fn, { ...page.args, chain: toChain(steps) });
		busy = false;
		if (stale) {
			stale = false;
			void ask();
		}
		if (!result.ok) return;
		const answer = (result.data ?? {}) as FlowResult;
		errors = answer.errors ?? [];
		report = answer.report ?? [];
		message = answer.message ?? '';
		// eslint-disable-next-line svelte/no-navigation-without-resolve -- navHref applies the base path
		if (answer.redirect && !errors.length) await goto(navHref(answer.redirect));
	}

	async function pick(id: string) {
		selected = id;
		await tick();
		panel?.focus();
	}

	async function close() {
		const id = selected;
		selected = null;
		// The canvas hides a node while it measures it again, and a hidden one cannot take focus.
		for (
			let frame = 0;
			frame < 10 && document.activeElement?.getAttribute('data-step') !== id;
			frame++
		) {
			await new Promise(requestAnimationFrame);
			document.querySelector<HTMLElement>(`[data-step="${id}"]`)?.focus();
		}
	}

	function change(field: FlowField, value: unknown) {
		if (!open) return;
		steps = setValue(steps, open.id, field.name, value);
		errors = errors.filter((e) => e.node !== open.id);
		// Asked already: that answer would put the old value back, so ask once more with this one.
		if (field.reload) void ask();
		else if (busy) stale = true;
	}

	function toggle(field: FlowField, value: string, on: boolean) {
		const chosen = Array.isArray(field.value) ? (field.value as string[]) : [];
		change(field, on ? [...chosen, value] : chosen.filter((v) => v !== value));
	}

	function drop() {
		if (!open) return;
		steps = remove(steps, open.id);
		selected = null;
	}

	/** The open step can go up or down when its neighbour has the same rank. */
	const canMove = (by: -1 | 1) => {
		const at = steps.findIndex((step) => step.id === selected);
		return at >= 0 && steps[at + by]?.rank === steps[at].rank;
	};

	onMount(() => {
		void import('$lib/flow/FlowCanvas.svelte').then((m) => (Canvas = m.default as never));
		void ask();
	});
</script>

<section class="flex min-h-0 flex-1 flex-col gap-3 p-4" aria-busy={busy}>
	<div class="flex flex-wrap items-center gap-2">
		<h2 class="mr-auto text-lg font-semibold">{title}</h2>
		{#if node.test}
			<Button size="sm" variant="outline" disabled={busy} onclick={() => send(node.test)}
				>Test</Button
			>
		{/if}
		{#if node.save && !readOnly}
			<Button size="sm" disabled={busy} onclick={() => send(node.save)}>Save</Button>
		{/if}
	</div>
	{#if notice}
		<p class="text-sm text-muted-foreground">{notice}</p>
	{/if}
	<div role="status" class="max-h-32 overflow-y-auto text-sm empty:hidden">
		{#if message}<p>{message}</p>{/if}
		{#each errorOf(null) as line (line)}
			<p class="text-destructive">{line}</p>
		{/each}
		{#if report.length}
			<ul class="list-disc pl-5">
				{#each report as line, at (at)}<li>{line}</li>{/each}
			</ul>
		{/if}
	</div>
	{#if !readOnly && palette.length}
		<div class="flex flex-wrap gap-2" role="group" aria-label="Add a step">
			{#each palette as item (item.kind)}
				<Button size="sm" variant="outline" disabled={busy} onclick={() => ask(item.kind)}>
					{item.label}
				</Button>
			{/each}
		</div>
	{/if}
	<div class="relative flex h-[34rem] gap-3">
		<div class="min-w-0 flex-1 rounded-md border">
			{#if Canvas}
				<Canvas nodes={drawn.nodes} edges={drawn.edges} />
			{/if}
		</div>
		{#if open}
			<!-- On a narrow screen the form lies over the canvas. -->
			<!-- svelte-ignore a11y_no_noninteractive_element_interactions (Escape closes it) -->
			<div
				bind:this={panel}
				tabindex="-1"
				role="group"
				aria-labelledby="{uid}-step"
				class="absolute inset-0 z-10 flex flex-col gap-3 overflow-y-auto rounded-md border bg-card p-4 md:static md:w-80 md:shrink-0"
				onkeydown={(e) => e.key === 'Escape' && void close()}
			>
				<div class="flex items-center gap-2">
					<h3 id="{uid}-step" class="mr-auto font-medium">{open.label}</h3>
					<Button size="sm" variant="ghost" onclick={close}>Close</Button>
				</div>
				{#each errorOf(open.id) as line (line)}
					<p class="text-sm text-destructive" role="alert">{line}</p>
				{/each}
				{#each open.fields as field (`${open.id}.${field.name}`)}
					{@const id = `${uid}-${field.name}`}
					<div class="flex flex-col gap-1">
						{#if field.type === 'choices'}
							<fieldset class="flex flex-col gap-1" disabled={readOnly}>
								<legend class="text-sm font-medium">{field.label}</legend>
								{#each field.options ?? [] as option (option.value)}
									<label class="flex items-center gap-2 text-sm">
										<Checkbox
											checked={Array.isArray(field.value) && field.value.includes(option.value)}
											disabled={readOnly}
											onCheckedChange={(on) => toggle(field, option.value, on === true)}
										/>
										{option.label}
									</label>
								{/each}
							</fieldset>
						{:else if field.type === 'boolean'}
							<label class="flex items-center gap-2 text-sm font-medium">
								<Checkbox
									checked={field.value === true}
									disabled={readOnly}
									onCheckedChange={(on) => change(field, on === true)}
								/>
								{field.label}
							</label>
						{:else}
							<label id="{id}-label" class="text-sm font-medium" for={id}>{field.label}</label>
							{#if field.type === 'choice' && field.search}
								<SearchPicker
									{id}
									disabled={readOnly}
									items={(field.options ?? []).map((o) => ({ id: o.value, label: o.label }))}
									value={String(field.value ?? '')}
									placeholder="Choose…"
									entityLabel="choices"
									onchange={(value) => change(field, value)}
								/>
							{:else if field.type === 'choice'}
								<NativeSelect
									{id}
									name={field.name}
									disabled={readOnly}
									value={String(field.value ?? '')}
									onchange={(e) => change(field, e.currentTarget.value)}
								>
									<NativeSelectOption value="">Choose…</NativeSelectOption>
									{#each field.options ?? [] as option (option.value)}
										<NativeSelectOption value={option.value}>{option.label}</NativeSelectOption>
									{/each}
								</NativeSelect>
							{:else if field.type === 'longtext'}
								<Textarea
									{id}
									name={field.name}
									disabled={readOnly}
									value={String(field.value ?? '')}
									onchange={(e) => change(field, e.currentTarget.value)}
								/>
							{:else}
								<Input
									{id}
									name={field.name}
									type="text"
									inputmode={field.type === 'number' ? 'decimal' : undefined}
									disabled={readOnly}
									value={String(field.value ?? '')}
									onchange={(e) => change(field, e.currentTarget.value)}
								/>
							{/if}
						{/if}
						{#if field.help}
							<p class="text-xs text-muted-foreground">{field.help}</p>
						{/if}
					</div>
				{/each}
				{#if !readOnly && !open.fixed}
					<div class="mt-auto flex gap-2">
						<Button
							size="sm"
							variant="outline"
							disabled={!canMove(-1)}
							onclick={() => open && (steps = move(steps, open.id, -1))}
						>
							Move up
						</Button>
						<Button
							size="sm"
							variant="outline"
							disabled={!canMove(1)}
							onclick={() => open && (steps = move(steps, open.id, 1))}
						>
							Move down
						</Button>
						<Button size="sm" variant="destructive" class="ml-auto" onclick={drop}>Remove</Button>
					</div>
				{/if}
			</div>
		{/if}
	</div>
</section>

<script lang="ts">
	import { Input } from '$lib/components/ui/input';
	import type { Setting } from './BlockSetting.svelte';
	import { resized, rowsOf } from './tree';

	let {
		setting,
		value,
		change
	}: { setting: Setting; value: unknown; change: (value: unknown, step?: boolean) => void } =
		$props();

	const cells = $derived(rowsOf(value));
	const rows = $derived(cells.length);
	const columns = $derived(cells[0]?.length ?? 0);
	/** The size under the pointer, as [rows, columns]. */
	let hover = $state.raw<[number, number] | null>(null);
	const shown = $derived(hover ?? [rows, columns]);
	let grid: HTMLElement;

	const upTo = (n: number | undefined) => Array.from({ length: n ?? 4 }, (_, i) => i + 1);

	// One stop for the Tab key; the arrows move within the grid.
	function step(event: KeyboardEvent, r: number, c: number) {
		const by = { ArrowUp: [-1, 0], ArrowDown: [1, 0], ArrowLeft: [0, -1], ArrowRight: [0, 1] }[
			event.key
		];
		if (!by) return;
		event.preventDefault();
		grid.querySelector<HTMLElement>(`[data-size="${r + by[0]}x${c + by[1]}"]`)?.focus();
	}
	function type(r: number, c: number, words: string) {
		change(cells.map((row, i) => (i === r ? row.map((old, j) => (j === c ? words : old)) : row)));
	}
</script>

<div
	bind:this={grid}
	class="grid w-fit gap-1"
	style:grid-template-columns="repeat({setting.columns ?? 4}, auto)"
	role="group"
	aria-label="Table size"
	onpointerleave={() => (hover = null)}
>
	{#each upTo(setting.rows) as r (r)}
		{#each upTo(setting.columns) as c (c)}
			<button
				type="button"
				data-size="{r}x{c}"
				aria-label="{r} by {c}"
				title="{r} rows, {c} columns"
				aria-pressed={r === rows && c === columns}
				tabindex={r === Math.max(rows, 1) && c === Math.max(columns, 1) ? 0 : -1}
				class="h-4 w-8 rounded-sm border {r <= shown[0] && c <= shown[1]
					? 'border-primary bg-primary/30'
					: 'border-border'}"
				onpointerenter={() => (hover = [r, c])}
				onfocus={() => (hover = [r, c])}
				onblur={() => (hover = null)}
				onkeydown={(event) => step(event, r, c)}
				onclick={() => change(resized(cells, r, c), true)}
			></button>
		{/each}
	{/each}
</div>
<p class="text-xs text-muted-foreground" aria-live="polite">
	{shown[0]}
	{shown[0] === 1 ? 'row' : 'rows'}, {shown[1]}
	{shown[1] === 1 ? 'column' : 'columns'}
</p>
<div class="flex flex-col gap-1">
	{#each cells as row, r (r)}
		<div class="flex gap-1">
			{#each row as cell, c (c)}
				<Input
					class="min-w-0 flex-1 px-2"
					aria-label="Row {r + 1}, column {c + 1}"
					maxlength={setting.max}
					value={cell}
					oninput={(event) => type(r, c, event.currentTarget.value)}
				/>
			{/each}
		</div>
	{/each}
</div>

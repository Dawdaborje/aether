<script lang="ts">
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import * as Popover from '$lib/components/ui/popover';
	import { cn } from '$lib/utils';
	import {
		addMonths,
		compare,
		formatDate,
		localeFirstDay,
		monthGrid,
		parseValue,
		type Ymd
	} from '$lib/components/ui/date-picker/calendar-math';

	/** Quick choices on the left, two months on the right: click the first day, then the last. */
	let {
		id,
		label,
		value,
		choices,
		onchange
	}: {
		id: string;
		label: string;
		/** A named period, or `{from, to}` with both days included. */
		value: unknown;
		choices: [string, string][];
		onchange: (value: unknown) => void;
	} = $props();

	const firstDay = localeFirstDay();
	const WEEKDAYS = Array.from({ length: 7 }, (_, i) =>
		// 2021-08-01 is a Sunday.
		new Intl.DateTimeFormat(undefined, { weekday: 'short' }).format(
			new Date(2021, 7, 1 + ((firstDay + i) % 7))
		)
	);
	const now = new Date();
	const today: Ymd = { y: now.getFullYear(), m: now.getMonth() + 1, d: now.getDate() };

	let open = $state(false);
	/** The month on the left. */
	let view = $state<Ymd>({ ...today, d: 1 });
	/** The first day, while the last one is still to be chosen. */
	let start = $state<Ymd | null>(null);
	let hover = $state<Ymd | null>(null);

	const range = $derived.by(() => {
		if (!value || typeof value !== 'object') return null;
		const { from, to } = value as { from?: string; to?: string };
		const [a, b] = [parseValue(from), parseValue(to)];
		return a && b ? { from: a, to: b } : null;
	});
	const named = $derived(typeof value === 'string' ? value : '');
	const marked = $derived.by(() => {
		if (!start) return range;
		const end = hover ?? start;
		return compare(end, start) < 0 ? { from: end, to: start } : { from: start, to: end };
	});

	const nice = (day: Ymd, year = true) =>
		new Intl.DateTimeFormat(undefined, {
			day: 'numeric',
			month: 'short',
			...(year ? { year: 'numeric' } : {})
		}).format(new Date(day.y, day.m - 1, day.d));
	const shown = $derived(
		range
			? `${nice(range.from, range.from.y !== range.to.y)} – ${nice(range.to)}`
			: (choices.find(([v]) => v === named)?.[1] ?? choices[0]?.[1] ?? '')
	);

	$effect(() => {
		if (!open) return;
		start = hover = null;
		view = addMonths({ ...(range?.to ?? today), d: 1 }, -1);
	});

	function pick(day: Ymd) {
		if (!start) {
			start = day;
			return;
		}
		const [from, to] = compare(day, start) < 0 ? [day, start] : [start, day];
		onchange({ from: formatDate(from), to: formatDate(to) });
		open = false;
	}

	const nav =
		'flex size-8 items-center justify-center rounded-md text-muted-foreground outline-none hover:bg-accent hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring';
</script>

<Popover.Root bind:open>
	<Popover.Trigger
		{id}
		type="button"
		class="flex h-9 min-w-44 items-center gap-2 rounded-md border border-input bg-background px-3 text-sm outline-none hover:bg-muted focus-visible:ring-2 focus-visible:ring-ring"
	>
		<AppIcon name="calendar" class="size-4 shrink-0 text-muted-foreground" />
		<span class="flex-1 truncate text-left">{shown}</span>
	</Popover.Trigger>
	<Popover.Content
		align="start"
		class="w-auto max-w-[calc(100vw-2rem)] flex-col gap-0 rounded-menu p-0 sm:flex sm:flex-row"
	>
		<div
			class="flex flex-wrap gap-0.5 border-border p-2 max-sm:border-b sm:w-40 sm:flex-col sm:flex-nowrap sm:border-r"
			role="group"
			aria-label={label}
		>
			{#each choices as [choice, name] (choice)}
				<button
					type="button"
					aria-pressed={!range && choice === named}
					class={cn(
						'rounded-md px-2 py-1.5 text-left text-sm outline-none hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring',
						!range &&
							choice === named &&
							'bg-primary text-primary-foreground hover:bg-primary hover:text-primary-foreground'
					)}
					onclick={() => {
						onchange(choice);
						open = false;
					}}
				>
					{name}
				</button>
			{/each}
		</div>
		<div class="p-3">
			<div class="flex items-center justify-between pb-2">
				<div class="flex">
					<button
						type="button"
						class={nav}
						aria-label="Previous year"
						onclick={() => (view = addMonths(view, -12))}>«</button
					>
					<button
						type="button"
						class={nav}
						aria-label="Previous month"
						onclick={() => (view = addMonths(view, -1))}
					>
						<AppIcon name="chevron-left" class="size-4" />
					</button>
				</div>
				<p class="text-xs text-muted-foreground" aria-live="polite">
					{start ? `From ${nice(start)}. Now the last day` : 'Choose the first day'}
				</p>
				<div class="flex">
					<button
						type="button"
						class={nav}
						aria-label="Next month"
						onclick={() => (view = addMonths(view, 1))}
					>
						<AppIcon name="chevron-right" class="size-4" />
					</button>
					<button
						type="button"
						class={nav}
						aria-label="Next year"
						onclick={() => (view = addMonths(view, 12))}>»</button
					>
				</div>
			</div>
			<div class="flex gap-6">
				{#each [view, addMonths(view, 1)] as month, i (i)}
					<div class={i === 1 ? 'hidden md:block' : ''}>
						<p class="pb-1 text-center text-sm font-medium">
							{new Intl.DateTimeFormat(undefined, { month: 'long', year: 'numeric' }).format(
								new Date(month.y, month.m - 1, 1)
							)}
						</p>
						<div class="grid grid-cols-7 gap-y-0.5 text-center">
							{#each WEEKDAYS as day (day)}
								<span class="flex h-7 items-center justify-center text-xs text-muted-foreground"
									>{day.slice(0, 2)}</span
								>
							{/each}
							{#each monthGrid(month.y, month.m, firstDay) as cell (`${cell.m}-${cell.d}`)}
								{#if cell.inMonth}
									{@const inside =
										marked && compare(cell, marked.from) >= 0 && compare(cell, marked.to) <= 0}
									{@const edge =
										marked && (compare(cell, marked.from) === 0 || compare(cell, marked.to) === 0)}
									<button
										type="button"
										aria-label={nice(cell)}
										aria-pressed={!!inside}
										aria-current={compare(cell, today) === 0 ? 'date' : undefined}
										class={cn(
											'size-8 text-sm outline-none hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring',
											compare(cell, today) === 0 && 'font-semibold underline underline-offset-4',
											inside && 'bg-primary/20',
											edge && 'rounded-md bg-primary text-primary-foreground hover:bg-primary'
										)}
										onmouseenter={() => (hover = cell)}
										onfocus={() => (hover = cell)}
										onclick={() => pick({ y: cell.y, m: cell.m, d: cell.d })}
									>
										{cell.d}
									</button>
								{:else}
									<span class="size-8"></span>
								{/if}
							{/each}
						</div>
					</div>
				{/each}
			</div>
		</div>
	</Popover.Content>
</Popover.Root>

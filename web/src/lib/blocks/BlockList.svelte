<script lang="ts" module>
	import type { Block, Place, Side } from './tree';

	/** What a block may ask of the page it stands on. */
	export interface BlockHost {
		values: Record<string, string>;
		/** A picture's address, or null while it is not there. */
		picture: (id: string) => string | null;
		/** Calls a function of the plugin; answers what went wrong, if anything. */
		send: (fn: string, payload: Record<string, unknown>) => Promise<string | null>;
		/** In a designer: blocks are picked and dragged instead of used. */
		edit?: {
			selected: string | null;
			place: Place | null;
			label: (block: Block) => string;
			pick: (id: string) => void;
			drag: (id: string, event: DragEvent) => void;
			over: (place: Place, event: DragEvent) => void;
			end: () => void;
		};
	}
</script>

<script lang="ts">
	import Self from './BlockList.svelte';
	import BlockForm from './BlockForm.svelte';
	import BlockLogo from './BlockLogo.svelte';
	import BlockScene from './BlockScene.svelte';
	import BlockCountdown from './BlockCountdown.svelte';
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import { colorOf, formatValue, hrefOf, inkOn } from './safe';
	import { leaving } from './leaving';
	import { rowsOf } from './tree';

	let {
		blocks,
		host,
		parent,
		side
	}: { blocks: Block[]; host: BlockHost; parent?: string; side?: Side } = $props();

	const str = (value: unknown) => (typeof value === 'string' ? value : '');
	const list = (value: unknown) => (Array.isArray(value) ? (value as Block[]) : []);
	const size = (block: Block) =>
		['s', 'm', 'l'].includes(str(block.size)) ? str(block.size) : 'm';
	const align = (block: Block) =>
		['left', 'center', 'right'].includes(str(block.align)) ? str(block.align) : 'left';
	const shown = (block: Block) =>
		formatValue(
			str(block.from) ? host.values[str(block.from)] : str(block.value),
			block.format,
			host.values[str(block.of)]
		);
	const share = (block: Block) => {
		const [part, whole] = [host.values[str(block.from)], host.values[str(block.of)]].map(Number);
		return block.bar === true && whole > 0 && part >= 0
			? Math.min(100, (part / whole) * 100)
			: null;
	};

	/** The button whose address is being opened: a second tap must not ask for it again. */
	let opening = $state<string | null>(null);
	/** The button that asked for a second tap (`again`). No dialog: a phone's Wi-Fi sign-in window may not show one. */
	let asked = $state<string | null>(null);
	async function follow(block: Block, event: MouseEvent) {
		if (opening) return event.preventDefault();
		if (str(block.again) && asked !== block.id) {
			asked = block.id;
			return event.preventDefault();
		}
		if ((block.link as { kind?: unknown } | undefined)?.kind !== 'local') return;
		opening = block.id;
		await leaving();
		opening = null;
	}

	function near(block: Block, event: DragEvent) {
		const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
		const after = event.clientY > box.top + box.height / 2;
		const next = blocks[blocks.indexOf(block) + 1]?.id;
		host.edit?.over({ parent, side, before: after ? next : block.id }, event);
	}
	const marked = (before?: string) => {
		const at = host.edit?.place;
		return Boolean(at && at.parent === parent && at.side === side && at.before === before);
	};
</script>

{#snippet draw(block: Block)}
	{#if block.type === 'image'}
		{@const url = host.picture(str(block.image))}
		{#if url}
			<img src={url} alt={str(block.alt)} class="picture {size(block)} {align(block)}" />
		{:else if host.edit}
			<div class="nopicture {size(block)} {align(block)}">{host.edit.label(block)}</div>
		{/if}
	{:else if block.type === 'band'}
		{@const url = host.picture(str(block.image))}
		<div class="band">
			{#if url}<img src={url} alt={str(block.alt) || str(block.title)} class="brand" />
				<!-- Its place until it is here: a logo that comes late must not push the code box off the screen. -->
			{:else if str(block.image)}<div class="brand wait"></div>{/if}
			{#if str(block.title)}<strong>{str(block.title)}</strong>{/if}
			{#if str(block.subtitle)}<span>{str(block.subtitle)}</span>{/if}
			{#each list(block.links) as link, at (at)}
				{@const href = hrefOf(link.link, host.values)}
				<!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- hrefOf applies the base path -->
				{#if href}<a {href}
						><i><AppIcon name={str(link.icon)} class="size-5" /></i><b>{str(link.text)}</b
						>{#if href.startsWith('tel:')}<i><AppIcon name="phone" class="size-5" /></i>{/if}</a
					>{/if}
			{/each}
		</div>
	{:else if block.type === 'heading'}
		<h2 class="{size(block)} {align(block)}" style:color={colorOf(block.color)}>
			{str(block.text)}
		</h2>
	{:else if block.type === 'text'}
		<p class="{size(block)} {align(block)}" style:color={colorOf(block.color)}>{str(block.text)}</p>
	{:else if block.type === 'button'}
		{@const href = hrefOf(block.link, host.values)}
		{@const color = colorOf(block.color)}
		{#if href || host.edit}
			<!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- hrefOf applies the base path -->
			<a
				{href}
				class="button"
				aria-busy={opening === block.id}
				onclick={(event) => void follow(block, event)}
				class:outline={block.style === 'outline'}
				class:link={block.style === 'link'}
				class:auto={block.width === 'auto'}
				style:--b-accent={color}
				style:--b-on-accent={color && inkOn(color)}
				>{#if opening !== block.id}<BlockLogo name={block.logo} /><AppIcon
						name={str(block.icon)}
						class="size-5"
					/>{/if}{opening === block.id
					? 'Loading…'
					: asked === block.id
						? str(block.again)
						: str(block.text)}</a
			>
		{/if}
	{:else if block.type === 'table'}
		{@const head = block.header === true}
		<table>
			<tbody>
				{#each rowsOf(block.cells) as row, r (r)}
					<tr>
						{#each row as cell, c (c)}
							{#if head && r === 0}<th scope="col">{cell}</th>{:else}<td>{cell}</td>{/if}
						{/each}
					</tr>
				{/each}
			</tbody>
		</table>
	{:else if block.type === 'space'}
		<div class="space {size(block)}"></div>
	{:else if block.type === 'line'}
		<hr />
	{:else if block.type === 'form'}
		<BlockForm {block} {host} />
	{:else if block.type === 'scene'}
		<BlockScene {block} />
	{:else if block.type === 'countdown'}
		<BlockCountdown {block} />
	{:else if block.type === 'cards'}
		{@const items = list(block.items)}
		<ul
			class="cards"
			class:rows={block.layout === 'list'}
			class:one={items.length === 1}
			class:two={items.length === 2 && block.layout !== 'list'}
		>
			{#each items as item, at (at)}
				{@const href = hrefOf(item.link, host.values)}
				<li class:marked={Boolean(str(item.badge))}>
					<!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- hrefOf applies the base path -->
					<a {href}>
						{#if str(item.badge)}<span class="badge">{str(item.badge)}</span>{/if}
						<strong
							><AppIcon name={str(item.mark)} class="size-5 shrink-0" />{str(item.title)}</strong
						>
						{#if str(item.was)}<small>Was <s>{str(item.was)}</s></small>{/if}
						<span class="price">{str(item.detail)}</span>
						{#if item.note}<small>{str(item.note)}</small>{/if}
						{#if str(item.action)}<span class="act"
								><AppIcon name={str(item.icon)} class="shrink-0" />{str(item.action)}</span
							>{/if}
					</a>
				</li>
			{:else}
				<li class="none">{str(block.empty)}</li>
			{/each}
		</ul>
	{:else if block.type === 'logos'}
		<div class="logos">
			{#if str(block.text)}<span class="lines">{str(block.text)}</span>{/if}
			<ul style:--in-line={Math.min(list(block.items).length, 7)}>
				{#each list(block.items) as item, at (at)}
					<li><BlockLogo name={item.logo} />{str(item.label)}</li>
				{/each}
			</ul>
		</div>
	{:else if block.type === 'code'}
		<p class="code">{str(block.text)}</p>
	{:else if block.type === 'figure'}
		{@const value = shown(block)}
		{@const part = share(block)}
		{#if value}
			<div class="figure">
				<span>{str(block.label)}</span><strong>{value}</strong>
				{#if part !== null}
					<div class="bar" aria-hidden="true"><div style:width="{part}%"></div></div>
				{/if}
			</div>
		{/if}
	{:else if block.type === 'alert'}
		{@const message = str(block.from) ? host.values[str(block.from)] : str(block.text)}
		{#if message}<p class="alert" role="alert">{message}</p>{/if}
	{:else if block.type === 'columns'}
		<div class="columns">
			{#each ['left', 'right'] as const as half (half)}
				<div><Self blocks={list(block[half])} {host} parent={block.id} side={half} /></div>
			{/each}
		</div>
	{/if}
{/snippet}

{#each blocks as block, at (block.id ?? at)}
	{#if host.edit}
		<!-- svelte-ignore a11y_no_static_element_interactions (the button inside picks it; dragging has buttons too) -->
		<div
			class="edit"
			class:selected={host.edit.selected === block.id}
			class:before={marked(block.id)}
			data-block={block.id}
			draggable="true"
			ondragstart={(event) => {
				event.stopPropagation();
				host.edit?.drag(block.id, event);
			}}
			ondragover={(event) => near(block, event)}
			ondragend={() => host.edit?.end()}
		>
			<button
				type="button"
				class="pick"
				aria-pressed={host.edit.selected === block.id}
				onclick={() => host.edit?.pick(block.id)}><span>{host.edit.label(block)}</span></button
			>
			<div inert={block.type !== 'columns'}>{@render draw(block)}</div>
		</div>
	{:else}
		{@render draw(block)}
	{/if}
{/each}
{#if host.edit}
	<!-- svelte-ignore a11y_no_static_element_interactions (a place to drop on) -->
	<div
		class="end"
		class:before={marked(undefined)}
		class:wide={blocks.length === 0}
		ondragover={(event) => host.edit?.over({ parent, side }, event)}
	>
		{#if blocks.length === 0}Drop here{/if}
	</div>
{/if}

<style>
	h2,
	p {
		margin: 0;
		white-space: pre-line;
		overflow-wrap: anywhere;
	}
	h2 {
		font-size: 1.5rem;
		font-weight: 700;
		line-height: 1.25;
		&.s {
			font-size: 1.15rem;
		}
		&.l {
			font-size: 2rem;
		}
	}
	p.s {
		font-size: 0.85rem;
	}
	p.l {
		font-size: 1.2rem;
	}
	.center {
		text-align: center;
		margin-inline: auto;
	}
	.right {
		text-align: end;
		margin-inline-start: auto;
	}
	.picture,
	.nopicture {
		display: block;
		max-width: 100%;
		border-radius: calc(var(--b-radius) / 2);
		&.s {
			width: 5rem;
		}
		&.m {
			width: 9rem;
		}
		&.l {
			width: 100%;
		}
	}
	.nopicture {
		padding: 1rem;
		border: 1px dashed currentColor;
		text-align: center;
		opacity: 0.6;
	}
	.button {
		display: flex;
		align-items: center;
		justify-content: center;
		gap: 0.6rem;
		min-height: 2.75rem;
		padding: 0.5rem 1rem;
		border: 2px solid var(--b-accent);
		border-radius: calc(var(--b-radius) * 2.5);
		background: var(--b-accent);
		color: var(--b-on-accent);
		font-weight: 600;
		text-align: center;
		text-decoration: none;
		&[aria-busy='true'] {
			opacity: 0.6;
		}
		&.outline {
			background: transparent;
			color: inherit;
		}
		&.auto {
			width: fit-content;
		}
		&.link {
			align-self: center;
			border: 0;
			background: transparent;
			color: inherit;
			text-decoration: underline;
		}
	}
	.band {
		display: flex;
		flex-direction: column;
		align-items: center;
		gap: 0.4rem;
		/* shortcut: meant as a page's first block; its negative top margin bleeds to the card edges. */
		margin: -1.5rem -1.5rem 0.5rem;
		padding: 2rem 1.5rem 1.75rem;
		border-radius: var(--b-radius) var(--b-radius) 0 0;
		background: linear-gradient(
			115deg,
			var(--b-accent) 0%,
			var(--b-accent) 45%,
			var(--b-accent2, var(--b-accent)) 55%,
			var(--b-accent2, var(--b-accent)) 100%
		);
		color: #fff;
		text-align: center;
	}
	.band strong {
		font-size: 1.4rem;
		font-weight: 800;
		line-height: 1.2;
	}
	.band span {
		font-size: 0.95rem;
		opacity: 0.92;
	}
	.band a {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 0.4rem;
		/* Wider than the words above it: a number with its country code stays on one line on a phone. */
		max-width: calc(100% + 1.5rem);
		margin: 0.6rem -0.75rem 0;
		padding: 0.2rem;
		border-radius: 2rem;
		background: #fff;
		color: var(--b-accent2, var(--b-accent));
		font-size: 0.8rem;
		line-height: 1.2;
		text-decoration: none;
		i {
			display: grid;
			flex: none;
			place-items: center;
			width: 2.1rem;
			height: 2.1rem;
			border-radius: 50%;
			background: var(--b-accent);
			color: var(--b-on-accent);
		}
		b + i {
			background: var(--b-accent2, var(--b-accent));
			color: var(--b-on-accent2, var(--b-on-accent));
		}
	}
	.band .brand {
		width: 11rem;
		height: 11rem;
		margin-bottom: 0.25rem;
		padding: 1.4rem;
		/* Not a border radius: that would also round off the picture inside the padding. */
		clip-path: circle();
		background: #fff;
		object-fit: contain;
	}
	.band .wait {
		visibility: hidden;
	}
	.space {
		height: 1.5rem;
		&.s {
			height: 0.5rem;
		}
		&.l {
			height: 3rem;
		}
	}
	hr {
		width: 100%;
		border: 0;
		border-top: 1px solid currentColor;
		opacity: 0.2;
	}
	table {
		width: 100%;
		border-collapse: separate;
		border-spacing: 0;
		border: 1px solid color-mix(in srgb, currentColor 20%, transparent);
		border-radius: var(--b-radius);
		overflow: hidden;
		font-size: 0.85rem;
	}
	th,
	td {
		padding: 0.4rem 0.55rem;
		border-bottom: 1px solid color-mix(in srgb, currentColor 20%, transparent);
		text-align: start;
		vertical-align: top;
		overflow-wrap: anywhere;
	}
	th {
		border-bottom: 2px solid var(--b-accent);
		font-weight: 700;
	}
	tr:last-child td {
		border-bottom: 0;
	}
	.cards {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(8rem, 1fr));
		gap: 0.75rem;
		margin: 0;
		padding: 0;
		list-style: none;
		&.rows {
			grid-template-columns: 1fr;
		}
		a {
			display: flex;
			flex-direction: column;
			gap: 0.25rem;
			height: 100%;
			padding: 0.9rem 0.6rem;
			border: 1.5px solid var(--b-accent);
			border-radius: var(--b-radius);
			background: linear-gradient(
				transparent 45%,
				color-mix(in srgb, var(--b-accent) 16%, transparent)
			);
			color: inherit;
			text-decoration: none;
		}
		/* Every other one in the second colour. */
		li:nth-child(even) {
			--b-accent: var(--b-accent2);
			--b-on-accent: var(--b-on-accent2);
		}
		strong {
			display: flex;
			align-items: center;
			gap: 0.4rem;
			font-size: 1.05rem;
			line-height: 1.3;
			overflow-wrap: anywhere;
		}
		.price {
			color: var(--b-accent);
			font-size: 1.9rem;
			font-weight: 800;
			line-height: 1.2;
			margin-bottom: 0.4rem;
		}
		.marked {
			grid-column: 1 / -1;
			a {
				border-width: 3px;
			}
		}
		.act {
			/* Down to the bottom, so the buttons of a row stand level. */
			display: flex;
			align-items: center;
			justify-content: center;
			/* Narrow, so icon and words stay on one line on a phone. */
			gap: 0.35rem;
			margin-top: auto;
			padding: 0.55rem 0.35rem;
			border-radius: calc(var(--b-radius) * 2.5);
			background: var(--b-accent);
			color: var(--b-on-accent);
			font-weight: 600;
			text-align: center;
		}
		.badge {
			align-self: flex-start;
			padding: 0.1rem 0.6rem;
			border-radius: 1rem;
			background: var(--b-accent);
			color: var(--b-on-accent);
			font-size: 0.8rem;
			font-weight: 600;
		}
		small {
			opacity: 0.75;
		}
		&.one,
		&.two {
			text-align: center;
			.badge {
				align-self: center;
			}
			strong {
				justify-content: center;
			}
		}
		/* Side by side, also when one is marked. Its badge lies on the edge, so the texts stand level. */
		&.two {
			grid-template-columns: repeat(2, minmax(0, 1fr));
			.marked {
				grid-column: auto;
			}
			.badge {
				margin-top: -1.8rem;
			}
		}
	}
	.logos {
		display: flex;
		flex-direction: column;
		align-items: center;
		gap: 0.4rem;
		font-size: 0.85rem;
		/* All on one line, up to seven; into the card's edges, so the names still fit on a phone. */
		ul {
			display: grid;
			grid-template-columns: repeat(var(--in-line), minmax(0, 5rem));
			justify-content: center;
			gap: 0.25rem;
			width: calc(100% + 1.5rem);
			margin: 0 -0.75rem;
			padding: 0;
			list-style: none;
		}
		li {
			display: flex;
			flex-direction: column;
			align-items: center;
			gap: 0.25rem;
			padding: 0.4rem 0 0.3rem;
			border: 1px solid color-mix(in srgb, currentColor 12%, transparent);
			border-radius: calc(var(--b-radius) / 2);
			font-size: clamp(0.55rem, 2.4vw, 0.7rem);
			font-weight: 600;
			white-space: nowrap;
		}
		.lines {
			display: flex;
			align-items: center;
			gap: 0.75rem;
			width: 100%;
			color: var(--b-accent2, var(--b-accent));
			font-size: 0.95rem;
			font-weight: 700;
			&::before,
			&::after {
				content: '';
				flex: 1;
				border-top: 1px solid color-mix(in srgb, currentColor 35%, transparent);
			}
		}
	}
	.code {
		padding: 0.75rem;
		border: 2px dashed var(--b-accent);
		border-radius: var(--b-radius);
		font-family: 'IBM Plex Mono', monospace;
		font-size: 2.25rem;
		line-height: 1.2;
		font-weight: 700;
		letter-spacing: 0.04em;
		text-align: center;
		user-select: all;
	}
	.figure {
		display: flex;
		flex-wrap: wrap;
		justify-content: space-between;
		gap: 0.35rem 1rem;
	}
	.bar {
		flex-basis: 100%;
		height: 0.5rem;
		overflow: hidden;
		border-radius: 1rem;
		background: color-mix(in srgb, currentColor 15%, transparent);
		div {
			height: 100%;
			background: var(--b-accent);
		}
	}
	.alert {
		padding: 0.75rem;
		border-radius: var(--b-radius);
		background: #fee2e2;
		color: #7f1d1d;
	}
	.columns {
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: 0.75rem;
		> div {
			display: flex;
			flex-direction: column;
			gap: 0.75rem;
			min-width: 0;
		}
	}
	a:focus-visible,
	.pick:focus-visible {
		outline: 3px solid var(--b-accent);
		outline-offset: 2px;
	}

	.edit {
		position: relative;
		min-height: 1rem;
		cursor: grab;
		&:hover {
			outline: 1px dashed var(--b-accent);
			outline-offset: 3px;
		}
		&.selected {
			outline: 2px solid var(--b-accent);
			outline-offset: 3px;
		}
	}
	/* Lies over the block; a column's own blocks lie over that. */
	.pick {
		position: absolute;
		inset: 0;
		border: 0;
		background: transparent;
		cursor: inherit;
		span {
			position: absolute;
			width: 1px;
			height: 1px;
			overflow: hidden;
			clip-path: inset(50%);
		}
	}
	.columns .edit {
		z-index: 1;
	}
	.columns {
		position: relative;
		pointer-events: none;
		> div {
			pointer-events: auto;
		}
	}
	.before::before {
		content: '';
		position: absolute;
		inset: -0.5rem 0 auto;
		height: 3px;
		border-radius: 3px;
		background: var(--b-accent);
	}
	.end {
		position: relative;
		min-height: 1rem;
		&.wide {
			padding: 1rem 0.25rem;
			border: 1px dashed currentColor;
			border-radius: 0.5rem;
			font-size: 0.75rem;
			text-align: center;
			opacity: 0.6;
		}
	}

	/* Tighter on a phone, see BlockPage. */
	@media (max-width: 30rem) {
		.band {
			gap: 0.2rem;
			margin-bottom: 0;
			padding-block: 0.75rem;
		}
		.band .brand {
			/* What the screen has left beside a header, two plans, ways to pay and a code box (31.75rem). */
			width: 7rem;
			width: clamp(4.5rem, 100svh - 31.75rem, 11rem);
			height: auto;
			aspect-ratio: 1;
			margin-bottom: 0;
			padding: 0.85rem;
			padding: clamp(0.55rem, 12.5svh - 3.95rem, 1.4rem);
		}
		/* Follows the width, so these stay on one line on the narrowest phones. */
		.band a {
			margin-top: 0.3rem;
			font-size: clamp(0.65rem, 3.5vw, 0.8rem);
		}
		h2:not(.s, .l) {
			font-size: 1.3rem;
		}
		.cards a {
			gap: 0;
			padding-block: 0.5rem;
		}
		.cards strong {
			font-size: clamp(0.8rem, 4.6vw, 1.05rem);
		}
		.cards .act {
			font-size: clamp(0.75rem, 3.9vw, 1rem);
		}
		.cards .price {
			margin-bottom: 0.25rem;
			font-size: 1.6rem;
		}
		.logos {
			gap: 0.25rem;
		}
	}
</style>

<script lang="ts">
	import { beforeNavigate } from '$app/navigation';
	import BlockPage from '$lib/blocks/BlockPage.svelte';
	import type { BlockHost } from '$lib/blocks/BlockList.svelte';
	import BlockSetting, { type Picture, type Setting } from '$lib/blocks/BlockSetting.svelte';
	import { fitPicture } from '$lib/blocks/fitPicture';
	import { pictureStore } from '$lib/blocks/pictures.svelte';
	import {
		find,
		flat,
		fresh,
		insert,
		move,
		remove,
		update,
		type Block,
		type Place
	} from '$lib/blocks/tree';
	import { Button } from '$lib/components/ui/button';
	import { Input } from '$lib/components/ui/input';
	import { NativeSelect, NativeSelectOption } from '$lib/components/ui/native-select';
	import type { PageNode } from '$lib/dsl/types';
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import { getPageState, text } from '$lib/pages/pageContext.svelte';

	/**
	 * `<block_designer source preview save publish picture add_picture save_element remove_element restore/>`: pages
	 * designed by dragging blocks onto a phone. The plugin says which pages, blocks and settings there are, draws the
	 * preview (the blocks `<blocks>` takes, with the same ids) and checks what is saved. See docs/plugin/pages.md.
	 */
	let { node }: { node: PageNode } = $props();

	interface Design {
		theme: Record<string, unknown>;
		pages: Record<string, Block[]>;
		[key: string]: unknown;
	}
	interface Kind {
		type: string;
		label: string;
		icon?: string;
		/** The pages it may stand on; none named means every page. */
		pages?: string[];
		/** The pages that cannot do without it. */
		needed?: string[];
		/** The settings a new one starts with. */
		start?: Record<string, unknown>;
		settings: Setting[];
	}
	interface Saved {
		id: string;
		name: string;
		blocks: Block[];
	}
	interface Source {
		design: Design;
		base?: string | null;
		published_at?: string | null;
		pages: { name: string; label: string }[];
		kinds: Kind[];
		look: Setting[];
		pictures: Picture[];
		elements: Saved[];
		versions: { id: string; created_at: string }[];
	}
	type Dragged = { id: string } | { kind: string } | { saved: string };

	const page = getPageState();
	const pictureOf = pictureStore(page, () => text(node.picture));

	let info = $state.raw<Source | null>(null);
	let design = $state.raw<Design | null>(null);
	let past = $state.raw<Design[]>([]);
	let current = $state('');
	let selected = $state<string | null>(null);
	let dirty = $state(false);
	let busy = $state(false);
	let notice = $state('');
	let error = $state('');
	let elementName = $state('');
	let dragged: Dragged | null = null;
	let place = $state.raw<Place | null>(null);
	let drawn = $state.raw<{
		theme: Record<string, unknown>;
		blocks: Block[];
		values: Record<string, string>;
	} | null>(null);

	const blocks = $derived(design?.pages[current] ?? []);
	const kindOf = (type: string) => info?.kinds.find((k) => k.type === type);
	const fits = (kind: Kind | undefined) =>
		Boolean(kind && (!kind.pages?.length || kind.pages.includes(current)));
	const label = (block: Block) =>
		kindOf(find(blocks, block.id)?.type ?? block.type)?.label ?? block.type;
	const open = $derived(find(blocks, selected));
	const openKind = $derived(open && kindOf(open.type));
	const locked = (id: string) => {
		const block = find(blocks, id);
		return block ? flat([block]).some((b) => kindOf(b.type)?.needed?.includes(current)) : false;
	};

	async function ask(
		attribute: unknown,
		payload: Record<string, unknown> = {}
	): Promise<Record<string, unknown> | null> {
		const fn = text(attribute);
		if (!page || !fn) return null;
		const result = await page.call(fn, { ...page.args, ...payload });
		return result.ok ? ((result.data ?? {}) as Record<string, unknown>) : null;
	}

	async function load() {
		const data = (await ask(node.source)) as unknown as Source | null;
		if (!data) return;
		info = data;
		design = data.design;
		current ||= data.pages[0]?.name ?? '';
		past = [];
		dirty = false;
	}
	$effect(() => {
		if (page?.plugin) void load();
	});

	// The plugin draws the preview, so it is what visitors get. The newest answer wins; while one is on its way the
	// last drawing stays.
	let asked = 0;
	$effect(() => {
		const payload = { design, page: current };
		if (!design || !current) return;
		const mine = ++asked;
		const timer = setTimeout(async () => {
			const answer = await ask(node.preview, payload);
			if (answer && mine === asked) drawn = answer as unknown as typeof drawn;
		}, 80);
		return () => clearTimeout(timer);
	});

	/** Something in the design changed. Typing in one box is one step to undo, not one per letter. */
	let lastChange = '';
	function set(next: Design, what = '') {
		if (design && (!what || what !== lastChange)) past = [...past.slice(-49), design];
		lastChange = what;
		design = next;
		dirty = true;
		notice = error = '';
	}
	const setBlocks = (next: Block[], what = '') =>
		design && set({ ...design, pages: { ...design.pages, [current]: next } }, what);
	function undo() {
		const before = past.at(-1);
		if (!before) return;
		past = past.slice(0, -1);
		design = before;
		lastChange = '';
		dirty = true;
	}

	function add(what: Dragged, at: Place) {
		let made: Block[] = [];
		if ('kind' in what) {
			const kind = kindOf(what.kind);
			if (kind && fits(kind)) made = [{ ...kind.start, id: '', type: kind.type }];
		} else if ('saved' in what) {
			made = info?.elements.find((e) => e.id === what.saved)?.blocks ?? [];
		}
		// Two columns cannot stand inside a column, and an element a page needs stands on it once.
		const unfit = flat(made).some(
			(b) =>
				!fits(kindOf(b.type)) ||
				(at.parent && Array.isArray(b.left)) ||
				(kindOf(b.type)?.needed?.includes(current) && flat(blocks).some((x) => x.type === b.type))
		);
		if (!made.length || unfit) {
			error = 'That element cannot go there.';
			return;
		}
		made = fresh(made, blocks);
		setBlocks(insert(blocks, made, at));
		selected = made[0].id;
	}

	function drop(event: DragEvent) {
		event.preventDefault();
		const [what, at] = [dragged, place];
		dragged = place = null;
		if (!what || !at) return;
		if (!('id' in what)) return add(what, at);
		const block = find(blocks, what.id);
		if (!block || at.before === what.id) return;
		if (at.parent && Array.isArray(block.left)) {
			error = 'Two columns cannot go inside a column.';
			return;
		}
		setBlocks(insert(remove(blocks, what.id), [block], at));
		selected = what.id;
	}

	function start(what: Dragged, event: DragEvent) {
		dragged = what;
		// Firefox starts no drag without data.
		event.dataTransfer?.setData('text/plain', '');
		if (event.dataTransfer) event.dataTransfer.effectAllowed = 'move';
	}

	const host: BlockHost = {
		get values() {
			return drawn?.values ?? {};
		},
		picture: pictureOf.get,
		send: async () => null,
		edit: {
			get selected() {
				return selected;
			},
			get place() {
				return place;
			},
			label,
			pick: (id) => (selected = id),
			drag: (id, event) => start({ id }, event),
			over(at, event) {
				if (!dragged) return;
				event.preventDefault();
				event.stopPropagation();
				place = at;
			},
			end: () => (dragged = place = null)
		}
	};

	async function keep(which: 'save' | 'publish', overwrite = false) {
		if (!design || busy) return;
		busy = true;
		const sent = design;
		const answer = await ask(node[which], { design: sent, base: info?.base ?? null, overwrite });
		busy = false;
		if (!answer) return;
		if (answer.conflict) {
			if (
				confirm(
					'Someone else saved this design while you were working. Replace what they saved with yours?'
				)
			)
				await keep(which, true);
			return;
		}
		if (info)
			info = {
				...info,
				base: String(answer.base ?? ''),
				published_at: (answer.published_at as string | undefined) ?? info.published_at,
				versions: (answer.versions as Source['versions'] | undefined) ?? info.versions
			};
		// Something changed while it was being saved: that is still unsaved.
		dirty = design !== sent;
		notice =
			which === 'publish'
				? 'Published. Guests see it now.'
				: 'Draft saved. Guests do not see it yet.';
	}

	async function restore(id: string) {
		if (
			!id ||
			!confirm('Put this version back as your draft? Guests see it only after you publish.')
		)
			return;
		const answer = await ask(node.restore, { id });
		if (answer?.design) set(answer.design as Design);
	}

	async function upload(file: File, side: number): Promise<string | null> {
		error = '';
		let data: string;
		try {
			data = await fitPicture(file, side, 400 * 1024);
		} catch {
			error = 'That file is not a picture this browser can open.';
			return null;
		}
		const made = await ask(node.add_picture, { name: file.name, data });
		if (!made || !info) return null;
		info = { ...info, pictures: [made as unknown as Picture, ...info.pictures] };
		return String(made.id);
	}

	async function saveElement() {
		const name = elementName.trim();
		if (!open || !name) return;
		const made = await ask(node.save_element, { name, blocks: [open] });
		if (!made || !info) return;
		info = { ...info, elements: [...info.elements, made as unknown as Saved] };
		elementName = '';
		notice = `Saved “${name}” under My elements.`;
	}
	async function dropElement(saved: Saved) {
		if (!confirm(`Remove “${saved.name}” from My elements? Pages that use it keep it.`)) return;
		if ((await ask(node.remove_element, { id: saved.id })) && info)
			info = { ...info, elements: info.elements.filter((e) => e.id !== saved.id) };
	}

	beforeNavigate((to) => {
		if (dirty && to.type !== 'leave' && !confirm('Leave without saving your design?')) to.cancel();
	});
	const when = (at: string) =>
		new Date(at).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });
</script>

<svelte:window onbeforeunload={(event) => dirty && event.preventDefault()} />

{#if info && design}
	<section class="flex min-h-0 w-full flex-1 flex-col" aria-busy={busy} data-part="block-designer">
		<header class="flex flex-wrap items-center gap-2 border-b border-border px-4 py-2">
			<div class="mr-auto flex flex-wrap gap-1" role="group" aria-label="Pages">
				{#each info.pages as p (p.name)}
					<Button
						size="sm"
						variant={p.name === current ? 'secondary' : 'ghost'}
						aria-pressed={p.name === current}
						onclick={() => ((current = p.name), (selected = null))}>{p.label}</Button
					>
				{/each}
			</div>
			{#if info.versions.length}
				<NativeSelect
					size="sm"
					aria-label="Earlier versions"
					value=""
					onchange={(e) => {
						void restore(e.currentTarget.value);
						e.currentTarget.value = '';
					}}
				>
					<NativeSelectOption value="">Earlier versions</NativeSelectOption>
					{#each info.versions as v (v.id)}
						<NativeSelectOption value={v.id}>{when(v.created_at)}</NativeSelectOption>
					{/each}
				</NativeSelect>
			{/if}
			<Button size="sm" variant="ghost" disabled={!past.length} onclick={undo}>Undo</Button>
			<Button size="sm" variant="outline" disabled={busy || !dirty} onclick={() => keep('save')}
				>Save draft</Button
			>
			<Button size="sm" disabled={busy} onclick={() => keep('publish')}>Publish</Button>
		</header>
		<p role="status" class="px-4 pt-2 text-sm text-muted-foreground">
			{#if error}<span class="text-destructive">{error}</span>
			{:else if notice}{notice}
			{:else if dirty}You have changes that are not saved.
			{:else if info.published_at}Guests see the version of {when(info.published_at)}.
			{:else}Nothing is published yet: guests see the starter design.{/if}
		</p>

		<div
			class="flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto p-4 lg:flex-row lg:overflow-hidden"
		>
			<aside class="flex shrink-0 flex-col gap-3 lg:w-52 lg:overflow-y-auto" aria-label="Elements">
				<h3 class="text-sm font-semibold">Elements</h3>
				<p class="text-xs text-muted-foreground">
					Drag one onto the phone, or click to add it at the end.
				</p>
				<div class="grid grid-cols-2 gap-2">
					{#each info.kinds.filter(fits) as kind (kind.type)}
						{@const used = Boolean(
							kind.needed?.includes(current) && flat(blocks).some((b) => b.type === kind.type)
						)}
						<button
							type="button"
							draggable={!used}
							disabled={used}
							title={used ? 'Already on this page' : undefined}
							class="flex cursor-grab flex-col items-center gap-1 rounded-md border border-border bg-card p-2 text-center text-xs hover:border-primary disabled:cursor-default disabled:opacity-40"
							ondragstart={(e) => start({ kind: kind.type }, e)}
							ondragend={() => (dragged = place = null)}
							onclick={() => add({ kind: kind.type }, {})}
						>
							<AppIcon name={kind.icon ?? 'layout'} class="size-5" />
							{kind.label}
						</button>
					{/each}
				</div>
				<h3 class="text-sm font-semibold">My elements</h3>
				{#each info.elements as saved (saved.id)}
					<div class="flex gap-1">
						<button
							type="button"
							draggable="true"
							class="min-w-0 flex-1 cursor-grab truncate rounded-md border border-border bg-card p-2 text-start text-xs hover:border-primary"
							ondragstart={(e) => start({ saved: saved.id }, e)}
							ondragend={() => (dragged = place = null)}
							onclick={() => add({ saved: saved.id }, {})}>{saved.name}</button
						>
						<Button
							size="sm"
							variant="ghost"
							aria-label="Remove {saved.name}"
							onclick={() => dropElement(saved)}
						>
							<AppIcon name="trash" class="size-4" />
						</Button>
					</div>
				{:else}
					<p class="text-xs text-muted-foreground">
						Select an element and save it here to use it again.
					</p>
				{/each}
			</aside>

			<!-- svelte-ignore a11y_no_static_element_interactions (where things are dropped; buttons do the same) -->
			<div
				class="flex min-h-[30rem] min-w-0 flex-1 justify-center lg:overflow-y-auto"
				ondrop={drop}
				ondragover={(e) => dragged && e.preventDefault()}
			>
				<div
					class="my-auto flex h-[42rem] w-full max-w-[24rem] overflow-y-auto rounded-[2rem] border-8 border-foreground/80"
					data-part="phone"
				>
					{#if drawn}<BlockPage theme={drawn.theme} blocks={drawn.blocks} {host} />{/if}
				</div>
			</div>

			<aside class="flex shrink-0 flex-col gap-4 lg:w-72 lg:overflow-y-auto" aria-label="Settings">
				{#if open && openKind}
					<div class="flex items-center gap-2">
						<h3 class="mr-auto text-sm font-semibold">{openKind.label}</h3>
						<Button size="sm" variant="ghost" onclick={() => (selected = null)}>Page look</Button>
					</div>
					<div class="flex flex-wrap gap-2">
						<Button size="sm" variant="outline" onclick={() => setBlocks(move(blocks, open.id, -1))}
							>Move up</Button
						>
						<Button size="sm" variant="outline" onclick={() => setBlocks(move(blocks, open.id, 1))}
							>Move down</Button
						>
						{#if !locked(open.id)}
							<Button
								size="sm"
								variant="destructive"
								onclick={() => {
									setBlocks(remove(blocks, open.id));
									selected = null;
								}}>Remove</Button
							>
						{/if}
					</div>
					{#if locked(open.id)}
						<p class="text-xs text-muted-foreground">
							This page cannot work without it, so it cannot be removed.
						</p>
					{/if}
					{#each openKind.settings as setting (`${open.id}.${setting.name}`)}
						<BlockSetting
							{setting}
							value={open[setting.name]}
							pictures={info.pictures}
							picture={pictureOf.get}
							{upload}
							change={(value, step) =>
								setBlocks(
									update(blocks, open.id, { [setting.name]: value }),
									step ? '' : `${open.id}.${setting.name}`
								)}
						/>
					{/each}
					{#if node.save_element}
						<form
							class="flex gap-2 border-t border-border pt-4"
							onsubmit={(e) => {
								e.preventDefault();
								void saveElement();
							}}
						>
							<Input
								aria-label="Name for My elements"
								placeholder="Name"
								maxlength={60}
								bind:value={elementName}
							/>
							<Button size="sm" type="submit" variant="outline" disabled={!elementName.trim()}
								>Save to My elements</Button
							>
						</form>
					{/if}
				{:else}
					<h3 class="text-sm font-semibold">Page look</h3>
					<p class="text-xs text-muted-foreground">
						The same on every page. Click something on the phone to change only that.
					</p>
					{#each info.look as setting (setting.name)}
						<BlockSetting
							{setting}
							value={design.theme[setting.name]}
							pictures={info.pictures}
							picture={pictureOf.get}
							{upload}
							change={(value) =>
								design &&
								set(
									{ ...design, theme: { ...design.theme, [setting.name]: value } },
									`theme.${setting.name}`
								)}
						/>
					{/each}
				{/if}
			</aside>
		</div>
	</section>
{/if}

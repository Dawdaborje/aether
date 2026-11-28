<script lang="ts">
	import type { Snippet } from 'svelte';
	import { resolve } from '$app/paths';
	import { brandingStore } from '$lib/branding/brandingStore.svelte';
	import { themeStore } from '$lib/theme/themeStore.svelte';
	import type { ScreenAlign, ScreenBlock, ScreenDef, ScreenTone } from '$lib/theme/types';

	/**
	 * A sign-in screen a theme ships as XML (`screens/<name>.xml`): panels of blocks, which rows,
	 * columns, cards and sections nest. The forms are the app's own and come in as snippets, so they
	 * behave as they do on the built-in screen. Every element carries `data-part="auth.<element>"`
	 * (and `data-id` when the theme named it), which is what a theme's stylesheet targets.
	 */
	let {
		def,
		forms = {}
	}: { def: ScreenDef; forms?: Partial<Record<ScreenBlock['type'], Snippet>> } = $props();

	const logo = $derived(themeStore.theme.shell?.branding?.logo ?? null);
	const TONES: Record<ScreenTone, string> = {
		default: 'bg-background text-foreground',
		muted: 'bg-muted text-foreground',
		primary: 'bg-primary text-primary-foreground'
	};
	const ITEMS: Record<ScreenAlign, string> = {
		start: 'items-start text-left',
		center: 'items-center text-center',
		end: 'items-end text-right'
	};
	const JUSTIFY: Record<string, string> = {
		start: 'justify-start',
		center: 'justify-center',
		end: 'justify-end',
		between: 'justify-between'
	};
	const TEXT_ALIGN: Record<string, string> = { start: 'text-left', center: 'text-center', end: 'text-right' };
	const GAPS: Record<string, string> = { sm: 'gap-2', md: 'gap-4', lg: 'gap-8' };
	const WIDTHS: Record<string, string> = { sm: 'max-w-sm', md: 'max-w-md', lg: 'max-w-lg' };
	const HEADINGS: Record<number, string> = {
		1: 'type-display text-3xl',
		2: 'type-headline text-xl',
		3: 'type-title'
	};

	const aside = $derived(def.aside ?? null);
	const asideRight = $derived(aside?.side === 'right');
	const overlay = $derived(def.layout === 'overlay');
	const prop = (block: ScreenBlock, key: string) => block.props?.[key];
	const text = (block: ScreenBlock, key: string) => String(prop(block, key) ?? '');
	/** The server checked these URLs (theme assets or https), so they hold no quotes. */
	const backdrop = (url: string | undefined | null) =>
		url ? `background-image: url("${url}"); background-size: cover; background-position: center;` : undefined;
</script>

{#snippet blocks(list: ScreenBlock[])}
	{#each list as block, i (i)}
		{#if block.type === 'brand'}
			<p class="flex items-center gap-2 text-sm font-semibold tracking-wide" data-part="auth.brand" data-id={block.id}>
				{#if logo && prop(block, 'show_logo') !== false}
					<img src={logo} alt="" class="size-7" />
				{/if}
				{prop(block, 'label') ?? brandingStore.appName}
			</p>
		{:else if block.type === 'heading'}
			{@const level = Number(prop(block, 'level') ?? 1)}
			{@const align = TEXT_ALIGN[text(block, 'align')] ?? ''}
			{#if level === 1}
				<h1 class="{HEADINGS[1]} {align}" data-part="auth.heading" data-id={block.id}>{prop(block, 'text')}</h1>
			{:else if level === 2}
				<h2 class="{HEADINGS[2]} {align}" data-part="auth.heading" data-id={block.id}>{prop(block, 'text')}</h2>
			{:else}
				<h3 class="{HEADINGS[3]} {align}" data-part="auth.heading" data-id={block.id}>{prop(block, 'text')}</h3>
			{/if}
		{:else if block.type === 'text'}
			<p
				class="text-sm {prop(block, 'muted') ? 'opacity-70' : ''} {TEXT_ALIGN[text(block, 'align')] ?? ''}"
				data-part="auth.text"
				data-id={block.id}
			>
				{prop(block, 'text')}
			</p>
		{:else if block.type === 'image'}
			<img
				src={text(block, 'src')}
				alt={text(block, 'alt')}
				class="max-h-64 w-full object-contain"
				data-part="auth.image"
				data-id={block.id}
			/>
		{:else if block.type === 'link'}
			<!-- eslint-disable svelte/no-navigation-without-resolve -- the href is app-relative or absolute, checked by the server -->
			<a
				class="text-sm underline"
				data-part="auth.link"
				data-id={block.id}
				href={text(block, 'href').startsWith('/') ? resolve(text(block, 'href') as '/') : text(block, 'href')}
				>{prop(block, 'label')}</a
			>
			<!-- eslint-enable svelte/no-navigation-without-resolve -->
		{:else if block.type === 'divider'}
			<hr class="w-full border-border" data-part="auth.divider" data-id={block.id} />
		{:else if block.type === 'spacer'}
			<div class="flex-1" data-part="auth.spacer" data-id={block.id}></div>
		{:else if block.type === 'row'}
			<div
				class="flex w-full flex-row items-center {GAPS[text(block, 'gap')] ?? 'gap-4'} {JUSTIFY[
					text(block, 'align')
				] ?? ''} {prop(block, 'wrap') ? 'flex-wrap' : ''}"
				data-part="auth.row"
				data-id={block.id}
			>
				{@render blocks(block.blocks ?? [])}
			</div>
		{:else if block.type === 'column'}
			<div
				class="flex w-full flex-col {GAPS[text(block, 'gap')] ?? 'gap-4'} {ITEMS[
					text(block, 'align') as ScreenAlign
				] ?? ''}"
				data-part="auth.column"
				data-id={block.id}
			>
				{@render blocks(block.blocks ?? [])}
			</div>
		{:else if block.type === 'card'}
			<div
				class="flex w-full flex-col gap-5 rounded-lg border border-border p-6 shadow-sm {TONES[
					(prop(block, 'tone') as ScreenTone) ?? 'default'
				] ?? TONES.default}"
				data-part="auth.card"
				data-id={block.id}
			>
				{@render blocks(block.blocks ?? [])}
			</div>
		{:else if block.type === 'section'}
			<section
				class="flex w-full flex-col gap-4 rounded-lg p-6 {prop(block, 'tone')
					? TONES[prop(block, 'tone') as ScreenTone]
					: ''} {ITEMS[text(block, 'align') as ScreenAlign] ?? ''}"
				style={backdrop(prop(block, 'background') as string | undefined)}
				data-part="auth.section"
				data-id={block.id}
			>
				{@render blocks(block.blocks ?? [])}
			</section>
		{:else if forms[block.type]}
			<div class="w-full" data-part="auth.{block.type}" data-id={block.id}>
				{@render forms[block.type]!()}
			</div>
		{/if}
	{/each}
{/snippet}

<div
	data-part="auth.screen"
	data-screen={def.name}
	data-layout={def.layout}
	style={backdrop(def.background)}
	class="min-h-screen w-full bg-background {def.layout === 'split' && aside
		? 'grid lg:grid-cols-[minmax(0,1.1fr)_minmax(0,1fr)]'
		: overlay
			? 'flex flex-col items-stretch justify-center gap-6 p-4 lg:flex-row lg:p-12'
			: 'flex flex-col'}"
>
	{#if aside}
		<aside
			data-part="auth.aside"
			data-id={aside.id}
			style={backdrop(aside.background)}
			class="flex flex-col justify-between gap-6 p-8 lg:p-12 {TONES[aside.tone ?? 'default']} {ITEMS[
				aside.align ?? 'start'
			]} {def.layout === 'split' ? `hidden lg:flex ${asideRight ? 'order-2' : ''}` : ''} {overlay
				? `rounded-lg lg:flex-1 ${asideRight ? 'lg:order-2' : ''}`
				: ''}"
		>
			{@render blocks(aside.blocks)}
		</aside>
	{/if}
	<main
		data-part="auth.main"
		data-id={def.main.id}
		style={backdrop(def.main.background)}
		class="flex flex-1 items-center px-6 py-12 {JUSTIFY[def.main.align ?? 'center']} {def.main.tone
			? TONES[def.main.tone]
			: ''} {overlay && aside ? 'lg:flex-none' : ''}"
	>
		<div
			data-part="auth.content"
			class="flex w-full flex-col gap-5 {WIDTHS[def.main.width ?? 'sm']} {overlay
				? 'rounded-lg bg-background/95 p-8 text-foreground shadow-lg backdrop-blur'
				: ''}"
		>
			{@render blocks(def.main.blocks)}
		</div>
	</main>
</div>

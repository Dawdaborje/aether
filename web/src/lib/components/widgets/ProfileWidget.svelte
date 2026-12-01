<script lang="ts">
	import type { PageNode } from '$lib/dsl/types';
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import * as Avatar from '$lib/components/ui/avatar';
	import { Badge, type BadgeVariant } from '$lib/components/ui/badge';
	import { useLiveTopic } from '$lib/pages/liveTopic.svelte';
	import { getPageState, text } from '$lib/pages/pageContext.svelte';
	import { isMediaFile, legacyImageSrc, mediaObjectUrl } from '$lib/media/api';

	/**
	 * `<profile source="employee_profile"/>`: the header of a record's page, the way a person or company is shown at
	 * the top of its page: a picture, the name as the page's heading, a line under it, badges, and a row of facts.
	 * `source` is called with the page's values and answers
	 * `{ title, subtitle?, image? (an uploaded file or an image address), badges?: [{ label, tone? }], items?: [{ label, value, icon?, href? }] }`, where
	 * `tone` is `default`, `secondary`, `destructive` or `outline`. It loads again after a save on the page and, with
	 * `topic`, when something is published there. Facts with no value are left out.
	 */
	let { node }: { node: PageNode } = $props();

	type Item = { label?: string; value?: unknown; icon?: string; href?: string };
	type Tag = { label?: string; tone?: string };

	const page = getPageState();
	const source = $derived(text(node.source));
	const live = useLiveTopic(() => node.topic);
	let data = $state<Record<string, unknown> | null>(null);
	let latest = 0;

	$effect(() => {
		void JSON.stringify(page?.args ?? {});
		void page?.tick;
		void live.n;
		const fn = source;
		if (!fn || !page) return;
		const current = ++latest;
		void page.call(fn, page.args).then((result) => {
			if (current !== latest) return;
			data = result.ok && result.data && typeof result.data === 'object' ? (result.data as Record<string, unknown>) : {};
		});
	});

	const str = (value: unknown) => (value === null || value === undefined ? '' : String(value).trim());
	const title = $derived(str(data?.title));
	const subtitle = $derived(str(data?.subtitle));
	// `image` is an uploaded file (`{ key, … }`, fetched with the session, which a bare `<img src>` cannot send) or an
	// older data URL / web address.
	let image = $state('');
	$effect(() => {
		const value = data?.image;
		if (!isMediaFile(value)) {
			image = legacyImageSrc(value);
			return;
		}
		const key = value.key;
		image = '';
		mediaObjectUrl(key, true)
			.then((url) => {
				if (isMediaFile(data?.image) && data.image.key === key) image = url;
			})
			.catch(() => {});
	});
	const initials = $derived(
		title
			.split(/\s+/)
			.filter(Boolean)
			.slice(0, 2)
			.map((word) => word[0]?.toUpperCase() ?? '')
			.join('')
	);
	const badges = $derived(
		(Array.isArray(data?.badges) ? (data.badges as Tag[]) : []).filter((tag) => str(tag?.label))
	);
	const items = $derived(
		(Array.isArray(data?.items) ? (data.items as Item[]) : []).filter((item) => str(item?.value))
	);
	const tones = new Set(['default', 'secondary', 'destructive', 'outline']);
	const tone = (value: unknown): BadgeVariant => (tones.has(str(value)) ? (str(value) as BadgeVariant) : 'secondary');
</script>

<section class="flex flex-col gap-5 border-b border-border pb-5" data-part="profile">
	{#if data === null}
		<div class="flex items-center gap-4" aria-busy="true">
			<div class="size-16 shrink-0 animate-pulse rounded-full bg-muted"></div>
			<div class="flex-1 space-y-2">
				<div class="h-6 w-48 animate-pulse rounded bg-muted"></div>
				<div class="h-4 w-64 animate-pulse rounded bg-muted"></div>
			</div>
		</div>
	{:else}
		<div class="flex items-center gap-4">
			<Avatar.Root class="size-16 shrink-0 text-lg" data-part="profile-image">
				{#if image}<Avatar.Image src={image} alt={title} class="object-cover" />{/if}
				<Avatar.Fallback>{initials}</Avatar.Fallback>
			</Avatar.Root>
			<div class="min-w-0 flex-1">
				<div class="flex flex-wrap items-center gap-2">
					<h1 class="truncate text-2xl font-semibold tracking-tight text-foreground" data-part="profile-title">
						{title}
					</h1>
					{#each badges as tag, i (i)}
						<Badge variant={tone(tag.tone)}>{str(tag.label)}</Badge>
					{/each}
				</div>
				{#if subtitle}
					<p class="mt-0.5 truncate text-sm text-muted-foreground" data-part="profile-subtitle">{subtitle}</p>
				{/if}
			</div>
		</div>
		{#if items.length > 0}
			<dl class="flex flex-wrap gap-x-8 gap-y-3" data-part="profile-items">
				{#each items as item, i (i)}
					<div class="min-w-0">
						<dt class="text-xs font-medium uppercase tracking-wide text-muted-foreground">{str(item.label)}</dt>
						<dd class="mt-0.5 flex items-center gap-1.5 text-sm text-foreground">
							{#if item.icon}<AppIcon name={item.icon} class="size-4 shrink-0 text-muted-foreground" />{/if}
							{#if str(item.href)}
								<a href={str(item.href)} class="truncate hover:underline">{str(item.value)}</a>
							{:else}
								<span class="truncate">{str(item.value)}</span>
							{/if}
						</dd>
					</div>
				{/each}
			</dl>
		{/if}
	{/if}
</section>

<script lang="ts">
	import { leaving } from '$lib/blocks/leaving';
	import { goto } from '$app/navigation';
	import BlockPage from '$lib/blocks/BlockPage.svelte';
	import type { BlockHost } from '$lib/blocks/BlockList.svelte';
	import { pictureStore } from '$lib/blocks/pictures.svelte';
	import {
		deviceType,
		fragmentValues,
		isLocalAddress,
		remember,
		remembered
	} from '$lib/blocks/safe';
	import type { Block } from '$lib/blocks/tree';
	import { navHref } from '$lib/components/layout/nav';
	import type { PageNode } from '$lib/dsl/types';
	import { getPageState, text } from '$lib/pages/pageContext.svelte';

	/**
	 * `<blocks source="guest_page" name="login" picture="guest_picture" fragment="time,code"/>`: a whole page drawn from
	 * blocks a plugin answers, for pages people design themselves. `source` gets the page's values and `page` (the
	 * `name`) and answers `{ theme, blocks, values, remember, refresh_secs }`. `fragment` names values read after the `#` of the
	 * address, which never reach the server, but for those `send` names too: `source` gets them in the request's body, so a
	 * page can ask for live figures. One the address does not have is sent as `remember` kept it. Blocks are data: words are drawn as words, never as HTML.
	 */
	let { node }: { node: PageNode } = $props();

	const page = getPageState();
	const pictures = pictureStore(page, () => text(node.picture));
	const list = (value: string | undefined) =>
		(value ?? '')
			.split(',')
			.map((n) => n.trim())
			.filter(Boolean);
	const names = $derived(list(text(node.fragment)));

	interface Answer {
		theme?: Record<string, unknown>;
		blocks?: Block[];
		values?: Record<string, string>;
		/** Kept in this browser's cookies, for a form field with that `remember`. */
		remember?: Record<string, string>;
		refresh_secs?: number;
	}
	let answer = $state.raw<Answer | null>(null);
	let failed = $state('');
	let hash = $state(location.hash);
	/** As JSON, so the page asks again when one of these changes and not for the rest of the `#`. */
	const sending = $derived(list(text(node.send)).filter((n) => names.includes(n)));
	const sent = $derived(JSON.stringify(fragmentValues(hash, sending)));

	async function load() {
		const fn = text(node.source);
		if (!page || !fn) return;
		const kept = Object.fromEntries(
			sending.flatMap((name) => {
				const value = remembered(name);
				return value ? [[name, value]] : [];
			})
		);
		const device = list(text(node.send)).includes('device_type') ? deviceType() : undefined;
		const result = await page.call(
			fn,
			{
				...(device && { device_type: device }),
				...kept,
				...JSON.parse(sent),
				...page.args,
				page: text(node.name) ?? ''
			},
			{ quiet: true }
		);
		// Visitors get plain words here, not the app's error dialog. A failed refresh leaves what is on screen and asks again.
		if (result.ok) {
			answer = (result.data ?? {}) as Answer;
			remember(answer.remember);
		} else if (answer) answer = { ...answer };
		else failed = result.error ?? 'This page did not load.';
	}
	$effect(() => {
		void page?.plugin;
		void JSON.stringify(page?.args ?? {});
		void sent;
		void load();
	});
	$effect(() => {
		const secs = Number(answer?.refresh_secs);
		if (!(secs >= 2)) return;
		const timer = setTimeout(() => void load(), secs * 1000);
		return () => clearTimeout(timer);
	});

	const host: BlockHost = {
		get values() {
			// What the server says is newer than what the address was opened with.
			return { ...fragmentValues(hash, names), ...answer?.values };
		},
		picture: pictures.get,
		async send(fn, payload) {
			if (!page || !fn) return null;
			const result = await page.call(fn, { ...page.args, ...payload }, { quiet: true });
			if (!result.ok) return result.error;
			const go = (result.data ?? {}) as { open_url?: unknown; open_page?: unknown };
			const url = go.open_url;
			if (typeof url === 'string' && (url.startsWith('https://') || isLocalAddress(url))) {
				location.assign(url);
				await leaving();
			}
			// eslint-disable-next-line svelte/no-navigation-without-resolve -- navHref applies the base path
			else if (typeof go.open_page === 'string') await goto(navHref(go.open_page));
			else await load();
			return null;
		}
	};
</script>

<svelte:window onhashchange={() => (hash = location.hash)} />

<div
	class="min-h-0 w-full flex-1 overflow-y-auto"
	aria-busy={!answer && !failed}
	data-part="blocks"
>
	{#if answer}
		<BlockPage theme={answer.theme ?? {}} blocks={answer.blocks ?? []} {host} />
	{:else if failed}
		<BlockPage theme={{}} blocks={[{ id: 'failed', type: 'alert', text: failed }]} {host} />
	{/if}
</div>

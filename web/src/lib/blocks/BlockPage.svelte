<script lang="ts">
	import BlockList, { type BlockHost } from './BlockList.svelte';
	import { themeStyle } from './safe';
	import type { Block } from './tree';

	/** Blocks on a card over a background, in the look of `theme`. */
	let {
		theme,
		blocks,
		host
	}: { theme: Record<string, unknown>; blocks: Block[]; host: BlockHost } = $props();

	const back = $derived((theme.background ?? {}) as Record<string, unknown>);
	const image = $derived(back.kind === 'image' ? host.picture(String(back.image ?? '')) : null);
	const dim = $derived(Math.min(90, Math.max(0, Number(back.dim) || 0)));
</script>

<div class="page" style={themeStyle(theme)}>
	{#if image}
		<!-- `image` is a data address made by pictureUrl: base64 only, so it cannot leave the quotes. -->
		<div class="back" style:background-image="url('{image}')"></div>
		<div class="back" style:background="rgb(0 0 0 / {dim}%)"></div>
	{/if}
	<div class="card"><BlockList {blocks} {host} /></div>
</div>

<style>
	.page {
		--b-accent: #0369a1;
		--b-on-accent: #ffffff;
		--b-text: #111827;
		--b-card: #ffffff;
		--b-back: #f3f4f6;
		--b-font: system-ui, sans-serif;
		--b-radius: 12px;
		position: relative;
		display: flex;
		width: 100%;
		min-height: 100%;
		padding: 1.25rem;
		background: var(--b-back);
		color: var(--b-text);
		font-family: var(--b-font);
		font-size: 1rem;
		line-height: 1.5;
	}
	.back {
		position: absolute;
		inset: 0;
		background-position: center;
		background-size: cover;
	}
	/* `margin: auto` centres the card and still lets a tall one scroll from its top. */
	.card {
		position: relative;
		display: flex;
		flex-direction: column;
		gap: 1rem;
		width: 100%;
		max-width: 26rem;
		margin: auto;
		padding: 1.5rem;
		border-radius: var(--b-radius);
		background: var(--b-card);
		box-shadow: 0 8px 30px rgb(0 0 0 / 0.18);
	}

	/* Tighter on a phone, so a sign-in page fits its screen (360 by about 620 with the browser's bars). */
	@media (max-width: 30rem) {
		.page {
			padding: 0.5rem;
		}
		.card {
			gap: 0.5rem;
			padding-bottom: 0.75rem;
		}
	}
</style>

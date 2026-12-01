<script lang="ts">
	import { goto } from '$app/navigation';
	import { navHref } from '$lib/components/layout/nav';
	import { manualPath, parseManualLink } from './api';

	/**
	 * The only place a manual's HTML reaches the page. It was sanitized on the server
	 * (`aether_docs`), which is what makes `{@html}` acceptable here and nowhere else.
	 * `manual:` links become app links (or call `onManual`, to stay inside the panel);
	 * other web links open in a new tab.
	 */
	let {
		html,
		onManual,
		termHref,
		page = false
	}: {
		html: string;
		/** On the full manual page: larger type than in the side panel. */
		page?: boolean;
		onManual?: (plugin: string, slug: string, anchor: string) => void;
		/** For a glossary definition: where its `#term` links to other terms go. */
		termHref?: (id: string) => string;
	} = $props();

	let container = $state<HTMLElement | null>(null);

	$effect(() => {
		void html;
		if (!container) return;
		for (const a of container.querySelectorAll<HTMLAnchorElement>('a[href]')) {
			const href = a.getAttribute('href') ?? '';
			const target = parseManualLink(href);
			if (target) {
				a.setAttribute('href', navHref(manualPath(target.plugin, target.slug, target.anchor)));
				a.dataset.manual = `${target.plugin}/${target.slug}#${target.anchor}`;
			} else if (termHref && /^#[a-z0-9_-]+$/i.test(href)) {
				a.setAttribute('href', termHref(href.slice(1)));
			} else if (/^https?:/i.test(href)) {
				a.target = '_blank';
				a.rel = 'noopener noreferrer';
			}
		}
	});

	function onclick(event: MouseEvent) {
		const a = (event.target as HTMLElement | null)?.closest<HTMLAnchorElement>('a[data-manual]');
		if (!a || event.button !== 0 || event.ctrlKey || event.metaKey || event.shiftKey) return;
		const [path, anchor = ''] = (a.dataset.manual ?? '').split('#');
		const slash = path.indexOf('/');
		event.preventDefault();
		if (onManual) onManual(path.slice(0, slash), path.slice(slash + 1), anchor);
		else void goto(a.getAttribute('href') ?? '/');
	}
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions (only delegates link clicks; links keep their own keyboard behaviour) -->
<div
	bind:this={container}
	class="manual-body max-w-none leading-relaxed"
	class:page
	class:text-sm={!page}
	{onclick}
>
	<!-- eslint-disable-next-line svelte/no-at-html-tags -- sanitized on the server; see above -->
	{@html html}
</div>

<style>
	.manual-body :global(h1) {
		font-size: 1.25rem;
		font-weight: 600;
		margin: 0 0 0.75rem;
	}
	.manual-body :global(h2) {
		font-size: 1.05rem;
		font-weight: 600;
		margin: 1.25rem 0 0.5rem;
	}
	.manual-body :global(h3) {
		font-weight: 600;
		margin: 1rem 0 0.4rem;
	}
	.manual-body :global(:is(h1, h2, h3, h4)) {
		scroll-margin-top: 1.5rem;
	}
	.manual-body :global(p),
	.manual-body :global(ul),
	.manual-body :global(ol) {
		margin: 0 0 0.75rem;
	}
	.manual-body :global(ul) {
		list-style: disc;
		padding-left: 1.25rem;
	}
	.manual-body :global(ol) {
		list-style: decimal;
		padding-left: 1.25rem;
	}
	.manual-body :global(li) {
		margin: 0.25rem 0;
	}
	.manual-body :global(a) {
		color: var(--primary);
		text-decoration: underline;
		text-underline-offset: 2px;
	}
	.manual-body :global(strong) {
		font-weight: 600;
		color: var(--foreground);
	}
	.manual-body :global(code) {
		font-family: var(--font-mono, monospace);
		font-size: 0.85em;
		background: var(--muted);
		padding: 0.1em 0.3em;
		border-radius: 0.25rem;
	}
	.manual-body :global(pre) {
		background: var(--muted);
		padding: 0.75rem 1rem;
		border-radius: 0.5rem;
		border: 1px solid var(--border);
		overflow-x: auto;
		margin: 0 0 1rem;
	}
	.manual-body :global(pre code) {
		background: none;
		padding: 0;
	}
	.manual-body :global(blockquote) {
		border-left: 3px solid var(--primary);
		background: var(--muted);
		padding: 0.5rem 1rem;
		border-radius: 0 0.375rem 0.375rem 0;
		margin: 0 0 1rem;
	}
	.manual-body :global(blockquote > :last-child) {
		margin-bottom: 0;
	}
	.manual-body :global(img) {
		max-width: 100%;
		height: auto;
		border-radius: 0.5rem;
		border: 1px solid var(--border);
	}
	.manual-body :global(hr) {
		border-color: var(--border);
		margin: 1.5rem 0;
	}
	.manual-body :global(table) {
		border-collapse: collapse;
		margin: 0 0 1rem;
		width: 100%;
		font-size: 0.875rem;
	}
	.manual-body :global(th) {
		text-align: left;
		font-weight: 600;
		background: var(--muted);
	}
	.manual-body :global(th),
	.manual-body :global(td) {
		border: 1px solid var(--border);
		padding: 0.4rem 0.6rem;
	}

	/* Full page: documentation-site type scale. */
	.page {
		font-size: 1rem;
		line-height: 1.75;
	}
	.page :global(h1) {
		font-size: 2rem;
		line-height: 1.2;
		letter-spacing: -0.02em;
		margin: 0 0 1rem;
	}
	.page :global(h1 + p) {
		font-size: 1.125rem;
		color: var(--muted-foreground);
	}
	.page :global(h2) {
		font-size: 1.5rem;
		letter-spacing: -0.01em;
		margin: 2.5rem 0 0.75rem;
		padding-top: 1.5rem;
		border-top: 1px solid var(--border);
	}
	.page :global(h3) {
		font-size: 1.125rem;
		margin: 1.75rem 0 0.5rem;
	}
	.page :global(p),
	.page :global(ul),
	.page :global(ol) {
		margin-bottom: 1rem;
	}

	/*
	 * Steps: a numbered list at the top level of a manual is drawn as a stepper, numbered
	 * circles joined by a line. Nested numbered lists stay plain.
	 * shortcut: ignores `<ol start>`, so a list continued after a break restarts at 1; read `start` if authors need it.
	 */
	.manual-body > :global(ol) {
		list-style: none;
		padding-left: 0;
		counter-reset: step;
	}
	.manual-body > :global(ol > li) {
		counter-increment: step;
		position: relative;
		padding: 0 0 1rem 2.5rem;
		margin: 0;
		min-height: 2rem;
	}
	.manual-body > :global(ol > li::before) {
		content: counter(step);
		position: absolute;
		left: 0;
		top: 0;
		width: 1.75rem;
		height: 1.75rem;
		border-radius: 9999px;
		display: grid;
		place-items: center;
		font-size: 0.8rem;
		font-weight: 600;
		line-height: 1;
		background: color-mix(in oklab, var(--primary) 12%, transparent);
		color: var(--primary);
		border: 1px solid color-mix(in oklab, var(--primary) 35%, transparent);
	}
	.manual-body > :global(ol > li::after) {
		content: '';
		position: absolute;
		left: calc(0.875rem - 0.5px);
		top: 2rem;
		bottom: 0.25rem;
		width: 1px;
		background: var(--border);
	}
	.manual-body > :global(ol > li:last-child) {
		padding-bottom: 0.25rem;
	}
	.manual-body > :global(ol > li:last-child::after) {
		display: none;
	}
	.manual-body > :global(ol > li > p:first-child) {
		margin-top: 0.1rem;
	}
	.page > :global(ol > li) {
		padding-bottom: 1.5rem;
	}
	.page > :global(ol > li > p:first-child) {
		margin-top: 0;
		font-weight: 600;
	}
	.page > :global(ol > li > p:first-child:last-child) {
		font-weight: inherit;
	}
</style>

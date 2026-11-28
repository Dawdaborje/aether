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
		termHref
	}: {
		html: string;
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
<div bind:this={container} class="manual-body prose-sm max-w-none text-sm leading-relaxed" {onclick}>
	<!-- eslint-disable-next-line svelte/no-at-html-tags -- sanitized on the server; see above -->
	{@html html}
</div>

<style>
	.manual-body :global(h1) { font-size: 1.25rem; font-weight: 600; margin: 0 0 0.75rem; }
	.manual-body :global(h2) { font-size: 1.05rem; font-weight: 600; margin: 1.25rem 0 0.5rem; }
	.manual-body :global(h3) { font-weight: 600; margin: 1rem 0 0.4rem; }
	.manual-body :global(p), .manual-body :global(ul), .manual-body :global(ol) { margin: 0 0 0.75rem; }
	.manual-body :global(ul) { list-style: disc; padding-left: 1.25rem; }
	.manual-body :global(ol) { list-style: decimal; padding-left: 1.25rem; }
	.manual-body :global(a) { color: var(--primary); text-decoration: underline; }
	.manual-body :global(code) { font-family: var(--font-mono, monospace); font-size: 0.85em; background: var(--muted); padding: 0.1em 0.3em; border-radius: 0.25rem; }
	.manual-body :global(pre) { background: var(--muted); padding: 0.75rem; border-radius: 0.375rem; overflow-x: auto; margin: 0 0 0.75rem; }
	.manual-body :global(img) { max-width: 100%; height: auto; }
	.manual-body :global(table) { border-collapse: collapse; margin: 0 0 0.75rem; }
	.manual-body :global(th), .manual-body :global(td) { border: 1px solid var(--border); padding: 0.25rem 0.5rem; }
</style>

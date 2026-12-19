import { SvelteMap } from 'svelte/reactivity';
import type { PageState } from '$lib/pages/pageContext.svelte';
import { pictureUrl } from './safe';

/** Pictures by id, each asked for once from the plugin's function, when it is first needed. */
export function pictureStore(page: PageState | undefined, fn: () => string | undefined) {
	const held = new SvelteMap<string, string | null>();
	// eslint-disable-next-line svelte/prefer-svelte-reactivity -- only remembers; nothing is drawn from it
	const asked = new Set<string>();
	return {
		held,
		get(id: string): string | null {
			const name = fn();
			if (id && name && page && !held.has(id) && !asked.has(id)) {
				asked.add(id);
				// Not now: this runs while the page is being drawn.
				queueMicrotask(
					() =>
						void page.call(name, { id }).then((r) => held.set(id, r.ok ? pictureUrl(r.data) : null))
				);
			}
			return held.get(id) ?? null;
		}
	};
}

import { authSession } from '$lib/auth/session.svelte';
import { orgStore } from '$lib/org/orgStore.svelte';
import { callPlugin } from '$lib/pages/pageContext.svelte';
import type { NavItem } from '$lib/theme/types';

/** What a `menu_children` function answered, as entries. Only paths of this app are kept. */
export function childEntries(answer: unknown): NavItem[] {
	if (!Array.isArray(answer)) return [];
	return answer.flatMap((row) => {
		const { label, href } = (row ?? {}) as { label?: unknown; href?: unknown };
		return typeof label === 'string' && label && typeof href === 'string' && /^\/(?!\/)/.test(href)
			? [{ label, href }]
			: [];
	});
}

/** What the `menu_children` functions answered, per person and organization. */
class NavChildren {
	private values = $state<Record<string, NavItem[]>>({});

	private key(fn: string): string {
		return `${authSession.me?.user?.id}|${orgStore.current}|${fn}`;
	}

	/** Ask the functions of `menus` again. Call from an effect, after a navigation. */
	load(menus: NavItem[]): void {
		for (const { childrenFrom: fn } of menus) {
			if (!fn) continue;
			const key = this.key(fn);
			const dot = fn.indexOf('.');
			void callPlugin(fn.slice(0, dot), fn.slice(dot + 1), {}, { quiet: true }).then((result) => {
				this.values[key] = result.ok ? childEntries(result.data) : [];
			});
		}
	}

	/**
	 * `menus` with each listing entry turned into a section: `All` (the page itself), then what its
	 * function listed. With nothing listed the entry stays a plain link.
	 */
	expand(menus: NavItem[]): NavItem[] {
		return menus.map((item) => {
			const listed = item.childrenFrom ? this.values[this.key(item.childrenFrom)] : undefined;
			if (!listed?.length) return item;
			const { href, badge, ...section } = item;
			return { ...section, children: [{ label: 'All', href, badge }, ...listed] };
		});
	}
}

export const navChildren = new NavChildren();

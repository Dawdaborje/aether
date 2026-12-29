import { untrack } from 'svelte';
import type { Crumb } from './crumbs';

/** `kind`: what the page shows, when its label is a record's name (`Ada Example`, an `Employee`). */
export type PageCrumb = Crumb & { kind?: string };

/**
 * The current page's breadcrumb trail, shared between the page (which knows it) and the
 * shell (whose `breadcrumbs` block may draw it). The page's control panel publishes its
 * crumbs here; while a `breadcrumbs` block is on screen the control panel shows only the
 * page's own title, so the trail is not drawn twice.
 */
class PageTrail {
	/** The crumbs the page published, or `null` when it published none. Raw, so a page can tell its own array apart. */
	crumbs = $state.raw<Crumb[] | null>(null);
	/** Names of the open page and of any opened over it (a dialog), for the browser tab: the last one counts. */
	names = $state.raw<{ label: string }[]>([]);
	/** How many `breadcrumbs` blocks are mounted. */
	shellBlocks = $state(0);

	/** The open page's name, `null` while no page has given one yet. */
	get name(): string | null {
		return this.names.at(-1)?.label ?? null;
	}

	get shellDrawsTrail(): boolean {
		return this.shellBlocks > 0;
	}
}

export const pageTrail = new PageTrail();

/** `Ada Example - Employee`, `Members - Acme` or `Desk`: the page, then what it is or belongs to. */
export function pageName(crumbs: PageCrumb[]): string {
	// The star of unsaved changes is for the page, not for the tab.
	const label = (crumbs.at(-1)?.label ?? '').replace(/ \*$/, '');
	const kind = crumbs.at(-1)?.kind ?? crumbs.at(-2)?.label;
	return kind && kind !== label ? `${label} - ${kind}` : label;
}

/** What the browser tab says. `app` is empty until the server has told the application's name. */
export function tabTitle(name: string | null, app: string): string {
	if (name === null || !(name || app)) return 'Loading...';
	return name && app && name !== app ? `${name} | ${app}` : name || app;
}

/**
 * Names the page in the browser tab. Every page needs this, `titleCrumb` or a control panel: a tab without a name
 * says it is loading. Call while the component is being set up; `null` leaves the name to another component.
 */
export function tabName(name: () => string | null): void {
	$effect(() => {
		const label = name();
		if (label === null) return;
		const mine = { label };
		pageTrail.names = [...untrack(() => pageTrail.names), mine];
		return () => {
			pageTrail.names = pageTrail.names.filter((other) => other !== mine);
		};
	});
}

/** Names a page that has no control panel. Call while the page's component is being set up. */
export function titleCrumb(label: string): void {
	tabName(() => label);
	$effect(() => {
		const mine = [{ label }];
		pageTrail.crumbs = mine;
		return () => {
			if (pageTrail.crumbs === mine) pageTrail.crumbs = null;
		};
	});
}

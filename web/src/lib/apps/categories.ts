/** Apps without a workspace are grouped here. */
export const OTHER_CATEGORY = 'Other';

/** Short names shown in full caps (`crm` → `CRM`, `erp_sales` → `ERP Sales`). */
const ACRONYMS = new Set(['api', 'crm', 'erp', 'hr', 'hrms', 'pos', 'ui', 'uom']);

/**
 * The name shown for a plugin's workspace: its own `label` when it has one, else one made from the
 * id (`erp_sales` → `ERP Sales`).
 */
export function categoryLabel(workspace: string | null | undefined, label?: string | null): string {
	if (label?.trim()) return label.trim();
	const name = (workspace ?? '').trim();
	if (!name) return OTHER_CATEGORY;
	return name
		.split(/[\s_-]+/)
		.filter(Boolean)
		.map((word) => {
			const lower = word.toLowerCase();
			if (ACRONYMS.has(lower)) return lower.toUpperCase();
			return lower.charAt(0).toUpperCase() + lower.slice(1);
		})
		.join(' ');
}

/** What a plugin is for, from its manifest (or its workspace's); `Other` when neither says. */
export function categoriesOf(plugin: { categories?: string[] | null }): string[] {
	return plugin.categories?.length ? plugin.categories : [OTHER_CATEGORY];
}

/** Each label with how many items carry it, by name, `Other` last. */
export function labelCounts<T>(
	items: T[],
	labelsOf: (item: T) => string[]
): { label: string; count: number }[] {
	const counts = new Map<string, number>();
	for (const item of items)
		for (const label of labelsOf(item)) counts.set(label, (counts.get(label) ?? 0) + 1);
	return [...counts.entries()]
		.sort(([a], [b]) => {
			if (a === OTHER_CATEGORY) return 1;
			if (b === OTHER_CATEGORY) return -1;
			return a.localeCompare(b);
		})
		.map(([label, count]) => ({ label, count }));
}

/** Lucide icons for well-known workspaces, shown when a group has no logo of its own. */
const CATEGORY_ICONS: Record<string, string> = {
	hrms: 'users',
	hr: 'users',
	erp: 'boxes',
	crm: 'handshake',
	accounting: 'banknote',
	base: 'package'
};

/** The icon for a group with no logo: its workspace's own, else a plain folder. */
export function categoryIcon(workspace: string | null | undefined): string {
	const key = (workspace ?? '').trim().toLowerCase();
	return CATEGORY_ICONS[key] ?? 'folder';
}

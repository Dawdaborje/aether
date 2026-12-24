/** Breadcrumb trails for the desk pages that are nested several levels deep. */

export type Crumb = { label: string; href?: string };

const ORG_SECTIONS: Record<string, string> = {
	overview: 'Overview',
	members: 'Members',
	roles: 'Roles',
	schedules: 'Schedules',
	plugins: 'Plugins',
	audit: 'Audit log',
	'plugin-activity': 'Plugin activity'
};

function decoded(segment: string): string {
	try {
		return decodeURIComponent(segment);
	} catch {
		return segment;
	}
}

/**
 * The trail for a page under `/system-administration/organizations/<db>/…`:
 * Organizations › Acme › Roles › editor. The overview page is the organization itself, so
 * its trail stops at the organization name. A single-organization installation never names
 * the organization: the trail starts at the section (the overview is "Organization").
 */
export function orgCrumbs(opts: {
	single: boolean;
	name: string;
	db: string;
	pathname: string;
}): Crumb[] {
	const base = `/system-administration/organizations/${opts.db}`;
	const after = opts.pathname.split(`/organizations/${opts.db}/`)[1] ?? '';
	const [section, ...rest] = after.split('/').filter(Boolean);
	const sectionLabel = section && section !== 'overview' ? ORG_SECTIONS[section] : undefined;

	if (opts.single && !sectionLabel) return [{ label: 'Organization' }];
	const trail: Crumb[] = opts.single
		? []
		: [{ label: 'Organizations', href: '/system-administration/organizations' }];
	if (!sectionLabel) return [...trail, { label: opts.name }];

	if (!opts.single) trail.push({ label: opts.name, href: `${base}/overview` });
	const detail = section === 'roles' && rest[0] ? decoded(rest[0]) : undefined;
	if (!detail) return [...trail, { label: sectionLabel }];
	return [...trail, { label: sectionLabel, href: `${base}/${section}` }, { label: detail }];
}

/** Settings pages that are not a group of settings. */
const OWN_PAGES: Record<string, string> = {
	appearance: 'Appearance',
	hooks: 'Save hooks',
	edge: 'Edge'
};

/** Acme settings › General (or Appearance), for a page at or under `home.href`. */
export function settingsCrumbs(
	pathname: string,
	groups: { slug: string; label: string }[],
	home: { label: string; href: string }
): Crumb[] {
	const slug = pathname.split(`${home.href}/`)[1]?.split('/')[0];
	if (!slug) return [{ label: home.label }];
	const label = OWN_PAGES[slug] ?? groups.find((g) => g.slug === slug)?.label;
	return [home, { label: label ?? decoded(slug) }];
}

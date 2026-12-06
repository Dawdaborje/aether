import { redirect } from '@sveltejs/kit';
import { resolve } from '$app/paths';
import type { PageLoad } from './$types';

export const prerender = false;

/** System administration opens on the organization (a single installation goes straight to its overview). */
export const load: PageLoad = () => {
	redirect(308, resolve('/system-administration/organizations'));
};

import { redirect } from '@sveltejs/kit';
import { resolve } from '$app/paths';
import type { PageLoad } from './$types';

export const prerender = false;

/** Old path: the plugins' pages are links in the system-administration sidebar now. */
export const load: PageLoad = () => {
	redirect(308, resolve('/system-administration'));
};

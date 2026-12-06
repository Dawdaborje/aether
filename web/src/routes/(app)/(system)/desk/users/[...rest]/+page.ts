import { redirect } from '@sveltejs/kit';
import { resolve } from '$app/paths';
import type { PageLoad } from './$types';

export const prerender = false;

/** Old path: users moved out of the desk into system administration. */
export const load: PageLoad = ({ params, url }) => {
	redirect(308, `${resolve('/system-administration/users')}${params.rest ? `/${params.rest}` : ''}${url.search}`);
};

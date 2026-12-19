import { redirect } from '@sveltejs/kit';
import { resolve } from '$app/paths';
import type { PageLoad } from './$types';

export const prerender = false;

/** Old path: organizations moved out of the desk into system administration. */
export const load: PageLoad = ({ params, url }) => {
	// Plugins and their activity are tools, not administration: they stayed in the desk, without an organization in the path.
	const page = params.rest?.split('/')[1];
	const tools: Record<string, '/desk/plugins' | '/desk/plugin-activity'> = {
		plugins: '/desk/plugins',
		'plugin-activity': '/desk/plugin-activity'
	};
	if (page && page in tools && params.rest.split('/').length === 2) redirect(308, resolve(tools[page]));
	redirect(308, `${resolve('/system-administration/organizations')}${params.rest ? `/${params.rest}` : ''}${url.search}`);
};

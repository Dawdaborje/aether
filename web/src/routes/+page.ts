import { redirect } from '@sveltejs/kit';
import { resolve } from '$app/paths';

// /web has no page of its own; login sends signed-in users on to their landing page.
export function load() {
	redirect(307, resolve('/login'));
}

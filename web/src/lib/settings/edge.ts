import { apiFetch } from '$lib/api/client';
import { answer, send } from '$lib/customize/overlaysApi';

/**
 * Aether Edge for one organization (`facets/core/src/edge.rs`): the secret the edge proves itself with, and the plugins
 * that use it. The secret is an inbound hook of Aether's own, so it has the same addresses as any other.
 */

export interface EdgePlugin {
	plugin: string;
	label: string;
	version: string;
	/** It answers the logins of devices. */
	login: boolean;
	/** It has devices and tasks for the edge. */
	devices: boolean;
	/** It ships a script that runs on the edge. */
	script: boolean;
	signed: boolean;
	ports: string[];
}

export interface EdgeSecret {
	address: string;
	has_secret: boolean;
	enabled: boolean;
	last_received_at: string | null;
	last_rejected_at: string | null;
	last_rejected_reason: string | null;
}

export interface NewSecret {
	secret: string;
	address: string;
	old_secret_works_for_hours: number | null;
}

const SECRET = '/api/ui/inbound/@edge';

export async function fetchEdge(): Promise<{ plugins: EdgePlugin[]; secret: EdgeSecret }> {
	const fallback = 'The edge settings could not be loaded.';
	const [{ plugins }, { hooks }] = await Promise.all([
		apiFetch('/api/ui/edge').then((res) => answer<{ plugins: EdgePlugin[] }>(res, fallback)),
		apiFetch(SECRET).then((res) => answer<{ hooks: EdgeSecret[] }>(res, fallback))
	]);
	return { plugins, secret: hooks[0] };
}

export async function makeEdgeSecret(): Promise<NewSecret> {
	return answer(await send(`${SECRET}/edge/secret`, 'POST'), 'The secret could not be made.');
}

export async function switchEdge(enabled: boolean): Promise<void> {
	await answer(
		await send(`${SECRET}/edge`, 'PATCH', { enabled }),
		'The edge could not be switched.'
	);
}

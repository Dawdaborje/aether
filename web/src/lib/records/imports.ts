import { apiFetch } from '$lib/api/client';

const known = new Map<string, Promise<boolean>>();

/**
 * Whether lists of `model` of `plugin` offer Import or Export (what its model file says). Asked of
 * the kernel once per model per session; a refusal or a network failure reads as no.
 */
function offers(plugin: string, model: string, what: 'import' | 'export'): Promise<boolean> {
	const key = `${what}|${plugin}|${model}`;
	let answer = known.get(key);
	if (!answer) {
		answer = apiFetch(`/api/plugins/${encodeURIComponent(plugin)}/kernel.${what}_ready`, {
			method: 'POST',
			headers: { 'Content-Type': 'application/json' },
			body: JSON.stringify({ model })
		})
			.then(
				async (res) =>
					res.ok && ((await res.json()) as Record<string, unknown>)[`${what}able`] === true
			)
			.catch(() => false);
		known.set(key, answer);
	}
	return answer;
}

export const importable = (plugin: string, model: string) => offers(plugin, model, 'import');
export const exportable = (plugin: string, model: string) => offers(plugin, model, 'export');

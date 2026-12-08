import { apiFetch } from '$lib/api/client';

const known = new Map<string, Promise<boolean>>();

/**
 * Whether people may import files into `model` of `plugin` (its model file says `import`). Asked
 * of the kernel once per model per session; a refusal or a network failure reads as no.
 */
export function importable(plugin: string, model: string): Promise<boolean> {
	const key = `${plugin}|${model}`;
	let answer = known.get(key);
	if (!answer) {
		answer = apiFetch(`/api/plugins/${encodeURIComponent(plugin)}/kernel.import_ready`, {
			method: 'POST',
			headers: { 'Content-Type': 'application/json' },
			body: JSON.stringify({ model })
		})
			.then(
				async (res) =>
					res.ok && ((await res.json()) as { importable?: boolean }).importable === true
			)
			.catch(() => false);
		known.set(key, answer);
	}
	return answer;
}

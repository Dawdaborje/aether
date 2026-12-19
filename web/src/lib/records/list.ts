import { apiFetch } from '$lib/api/client';

/** The rows of a list that has a `model` and no `source`: the server reads them as the person. */
export async function listRecords(body: Record<string, unknown>) {
	try {
		const res = await apiFetch('/api/ui/list-records', {
			method: 'POST',
			headers: { 'Content-Type': 'application/json' },
			body: JSON.stringify(body)
		});
		const data = (await res.json().catch(() => null)) as { error?: string } | null;
		return res.ok
			? { ok: true as const, data, error: null }
			: { ok: false as const, data: null, error: data?.error ?? `HTTP ${res.status}` };
	} catch (error) {
		return { ok: false as const, data: null, error: String(error) };
	}
}

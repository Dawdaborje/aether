import { base } from '$app/paths';

/** A logo a bridge brings, by name: its own (`modem_pay`), or one of its services' (`modem_pay/wave`). `null` when it is no such name. */
export function namedLogoUrl(name: unknown): string | null {
	return typeof name === 'string' && /^[a-z0-9_]+(\/[a-z0-9_]+)?$/.test(name)
		? `${base}/bridges/${name}.svg`
		: null;
}

/** Public URL for a bridge logo under `static/bridges/<feature_key>.svg`. */
export function bridgeLogoUrl(featureKey: string): string {
	return `${base}/bridges/${encodeURIComponent(featureKey)}.svg`;
}

/**
 * An app's accent: one of the theme's five chart colours, picked from its plugin id so an
 * app keeps its colour everywhere and a theme recolours every app at once.
 */
export function appAccent(id: string): string {
	let hash = 0;
	for (const char of id) hash = (hash * 31 + char.charCodeAt(0)) | 0;
	return `var(--chart-${(Math.abs(hash) % 5) + 1})`;
}

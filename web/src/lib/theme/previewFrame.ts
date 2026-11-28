import { fromApi, themeStore } from './themeStore.svelte';
import type { ThemeApiResponse } from './types';

/**
 * A theme preview frame: the app opened with `?theme_preview` inside the theme editor takes its
 * theme from the editor (its parent window, same origin only) instead of the server, so the
 * editor can show a narrow and a wide window drawn with an unpublished draft.
 */

export const THEME_PREVIEW_MESSAGE = 'aether.theme-preview';
export const THEME_PREVIEW_READY = 'aether.theme-preview-ready';

/** Whether this window is a preview frame. */
export function isPreviewFrame(): boolean {
	if (typeof window === 'undefined' || window.parent === window) return false;
	return new URLSearchParams(window.location.search).has('theme_preview');
}

/** In a preview frame, take themes from the parent; returns a function that stops listening. */
export function listenForPreviewTheme(): () => void {
	if (!isPreviewFrame()) return () => {};
	const onMessage = (event: MessageEvent) => {
		if (event.origin !== window.location.origin || event.source !== window.parent) return;
		const data = event.data as { type?: string; theme?: ThemeApiResponse } | null;
		if (data?.type !== THEME_PREVIEW_MESSAGE || !data.theme) return;
		themeStore.pinPreview(fromApi(data.theme));
	};
	window.addEventListener('message', onMessage);
	window.parent.postMessage({ type: THEME_PREVIEW_READY }, window.location.origin);
	return () => window.removeEventListener('message', onMessage);
}

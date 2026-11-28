import { themeStore } from './themeStore.svelte';

/** The Carbon theme for the viewer's mode; null follows the system preference. */
export function carbonThemeFor(mode: 'light' | 'dark' | null, prefersDark: boolean): 'white' | 'g100' {
	return (mode ?? (prefersDark ? 'dark' : 'light')) === 'dark' ? 'g100' : 'white';
}

/** Keep `<html theme>` (Carbon's theme switch) in step with the viewer's mode and the OS; returns a cleanup. */
export function syncCarbonMode(): () => void {
	const mq = matchMedia('(prefers-color-scheme: dark)');
	const apply = () => {
		// Same rule as the rest of the app: the viewer's choice, else the theme's forced mode.
		const { colorMode } = themeStore.theme;
		const mode = themeStore.userMode ?? (colorMode === 'system' ? null : colorMode);
		document.documentElement.setAttribute('theme', carbonThemeFor(mode, mq.matches));
	};
	apply();
	mq.addEventListener('change', apply);
	// Re-applies when the viewer's mode or the theme changes (both are reactive).
	const stopEffect = $effect.root(() => {
		$effect(apply);
	});
	return () => {
		mq.removeEventListener('change', apply);
		stopEffect();
	};
}

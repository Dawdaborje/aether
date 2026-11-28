import { themeStore } from './themeStore.svelte';

/** The Carbon theme for the viewer's mode; null follows the system preference. */
export function carbonThemeFor(mode: 'light' | 'dark' | null, prefersDark: boolean): 'white' | 'g100' {
	return (mode ?? (prefersDark ? 'dark' : 'light')) === 'dark' ? 'g100' : 'white';
}

/** Keep `<html theme>` (Carbon's theme switch) in step with the viewer's mode and the OS; returns a cleanup. */
export function syncCarbonMode(): () => void {
	const mq = matchMedia('(prefers-color-scheme: dark)');
	const apply = () =>
		document.documentElement.setAttribute('theme', carbonThemeFor(themeStore.userMode, mq.matches));
	apply();
	mq.addEventListener('change', apply);
	// Re-applies when the viewer picks light/dark/system (userMode is reactive).
	const stopEffect = $effect.root(() => {
		$effect(apply);
	});
	return () => {
		mq.removeEventListener('change', apply);
		stopEffect();
	};
}

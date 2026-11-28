import { browserStorage } from '$lib/browserStorage';
import { apiFetch } from '$lib/api/client';
import { queryClient } from '$lib/api/query';
import { applyColorMode, applyTheme, resolveColorMode } from './applyTheme';
import { defaultTheme } from './default';
import type { ThemeApiResponse, ThemeConfig, ThemeColorMode } from './types';

/** The theme the app draws from an `/api/ui/theme` answer (also a theme-edit preview). */
export function fromApi(payload: ThemeApiResponse): ThemeConfig {
	// The server says "fallback" when the organization has no theme: the built-in
	// default theme (baked into the app) is used, whatever tokens came with it.
	if (payload.source !== 'organization') return defaultTheme;

	const mode = (
		['light', 'dark', 'system'].includes(payload.color_mode) ? payload.color_mode : 'system'
	) as ThemeColorMode;

	return {
		name: payload.name,
		label: payload.label,
		colorMode: mode,
		source: payload.source === 'organization' ? 'organization' : 'fallback',
		tokens: {
			light: payload.tokens.light,
			dark: payload.tokens.dark,
			radius: payload.tokens.radius,
			fontSans: payload.tokens.font_sans,
			fontMono: payload.tokens.font_mono,
			fontHeading: payload.tokens.font_heading,
			density: (['compact', 'comfortable', 'spacious'] as const).find(
				(d) => d === payload.tokens.density
			),
			shape: payload.tokens.shape,
			type: payload.tokens.type,
			elevation: payload.tokens.elevation,
			motion: payload.tokens.motion,
			focus: payload.tokens.focus,
			apps: payload.tokens.apps,
			launcher: payload.tokens.launcher,
			field: payload.tokens.field,
			table: payload.tokens.table
		},
		layout: payload.layout || 'default',
		errorPages: payload.error_pages || 'default',
		nav: payload.nav ?? null,
		layoutDef: payload.layout_def ?? null,
		errorPagesDef: payload.error_pages_def ?? null,
		shell: payload.shell ?? null
	};
}

const MODE_KEY = 'aether-color-mode';
/** The current theme's mode, kept so `app.html` can colour the page before the app has loaded. */
const THEME_MODE_KEY = 'aether-theme-color-mode';

function readStoredMode(): 'light' | 'dark' | null {
	try {
		const v = browserStorage()?.getItem(MODE_KEY);
		return v === 'light' || v === 'dark' ? v : null;
	} catch {
		return null;
	}
}

class ThemeStore {
	theme = $state<ThemeConfig>(defaultTheme);
	/** The viewer's own choice; null follows the theme's mode (system by default). */
	userMode = $state<'light' | 'dark' | null>(null);
	isDark = $state(false);
	loading = $state(false);
	error = $state<string | null>(null);

	constructor() {
		if (typeof window !== 'undefined') this.userMode = readStoredMode();
		applyTheme(this.theme);
		this.syncMode();
		if (typeof window !== 'undefined') {
			// While following the system, track OS changes live.
			window
				.matchMedia('(prefers-color-scheme: dark)')
				.addEventListener('change', () => this.syncMode());
			// After sleep/unlock the OS preference can flap; re-assert our stored choice.
			document.addEventListener('visibilitychange', () => {
				if (document.visibilityState === 'visible') this.syncMode();
			});
		}
	}

	private syncMode() {
		applyColorMode(this.userMode ?? this.theme.colorMode);
		this.isDark = resolveColorMode(this.userMode ?? this.theme.colorMode) === 'dark';
		try {
			browserStorage()?.setItem(THEME_MODE_KEY, this.theme.colorMode);
		} catch {
			/* storage unavailable: the first paint follows the system instead */
		}
	}

	/** Set the viewer's preference; null goes back to the system setting. */
	setUserMode(mode: 'light' | 'dark' | null) {
		this.userMode = mode;
		try {
			const storage = browserStorage();
			if (mode) storage?.setItem(MODE_KEY, mode);
			else storage?.removeItem(MODE_KEY);
		} catch {
			/* storage unavailable: the choice lasts for this session only */
		}
		this.syncMode();
	}

	setTheme(theme: ThemeConfig) {
		this.theme = theme;
		applyTheme(theme);
		this.syncMode();
	}

	/** A theme handed in by the theme editor (a preview frame); loads from the server keep it. */
	private pinned: ThemeConfig | null = null;

	pinPreview(theme: ThemeConfig) {
		this.pinned = theme;
		this.setTheme(theme);
	}

	private inflight: Promise<void> | null = null;

	/** Load the theme; callers that ask while a load is running share it. */
	loadFromApi(baseUrl = ''): Promise<void> {
		this.inflight ??= this.fetchTheme(baseUrl).finally(() => {
			this.inflight = null;
		});
		return this.inflight;
	}

	private async fetchTheme(baseUrl: string) {
		if (this.pinned) {
			this.setTheme(this.pinned);
			return;
		}
		this.loading = true;
		this.error = null;
		try {
			const data = await queryClient.fetchQuery({
				queryKey: ['theme', baseUrl],
				queryFn: async () => {
					const res = await apiFetch(`${baseUrl}/api/ui/theme`);
					if (!res.ok) throw new Error(`theme API ${res.status}`);
					return (await res.json()) as ThemeApiResponse;
				},
				staleTime: 0,
				retry: false
			});
			// A preview theme that arrived while this load was running wins.
			this.setTheme(this.pinned ?? fromApi(data));
		} catch (err) {
			this.error = err instanceof Error ? err.message : 'Failed to load theme';
			this.setTheme(defaultTheme);
		} finally {
			this.loading = false;
		}
	}
}

export const themeStore = new ThemeStore();

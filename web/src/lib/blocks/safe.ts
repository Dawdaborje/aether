import { navHref } from '$lib/components/layout/nav';

/**
 * What `<blocks>` may put on a page. The blocks come from a plugin, which got them from a person, so every link, colour
 * and picture is checked here again before it reaches the document. Nothing here ever becomes HTML or free CSS.
 */

const COLOR = /^#[0-9a-f]{6}$/i;

export const FONTS: Record<string, string> = {
	plex: "'IBM Plex Sans Variable', sans-serif",
	noto: "'Noto Sans Variable', sans-serif",
	system: 'system-ui, sans-serif',
	serif: 'ui-serif, Georgia, serif',
	rounded: "ui-rounded, 'Nunito', 'Arial Rounded MT Bold', system-ui, sans-serif",
	mono: "'IBM Plex Mono', monospace"
};

export const colorOf = (value: unknown): string | undefined =>
	typeof value === 'string' && COLOR.test(value) ? value : undefined;

/** Dark or white writing, whichever is easier to read on this colour. */
export function inkOn(color: string): string {
	const [r, g, b] = [1, 3, 5]
		.map((at) => parseInt(color.slice(at, at + 2), 16) / 255)
		.map((c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
	return 0.2126 * r + 0.7152 * g + 0.0722 * b > 0.3 ? '#111827' : '#ffffff';
}

/** The look as CSS variables; a value that is not right is left out and the style sheet's own stands. */
export function themeStyle(theme: unknown): string {
	const t = (theme ?? {}) as Record<string, unknown>;
	const back = (t.background ?? {}) as Record<string, unknown>;
	const accent = colorOf(t.accent);
	const radius = Number(t.radius);
	const accent2 = colorOf(t.accent2) ?? accent;
	const vars: [string, string | undefined][] = [
		['--b-accent', accent],
		['--b-on-accent', accent && inkOn(accent)],
		['--b-accent2', accent2],
		['--b-on-accent2', accent2 && inkOn(accent2)],
		['--b-text', colorOf(t.text)],
		['--b-card', colorOf(t.card)],
		['--b-back', colorOf(back.color)],
		[
			'--b-font',
			typeof t.font === 'string' && Object.hasOwn(FONTS, t.font) ? FONTS[t.font] : undefined
		],
		['--b-radius', radius >= 0 && radius <= 32 ? `${radius}px` : undefined]
	];
	return vars.flatMap(([name, value]) => (value ? [`${name}:${value}`] : [])).join(';');
}

/** A picture as an address: PNG, JPEG, WebP or SVG in base64. An SVG is safe here: a `data:` URL in an `<img>` or a CSS background never runs its scripts. */
export function pictureUrl(answer: unknown): string | null {
	const { type, data } = (answer ?? {}) as { type?: unknown; data?: unknown };
	if (!['image/png', 'image/jpeg', 'image/webp', 'image/svg+xml'].includes(String(type)))
		return null;
	if (typeof data !== 'string' || !/^[A-Za-z0-9+/]+={0,2}$/.test(data)) return null;
	return `data:${String(type)};base64,${data}`;
}

/**
 * An address on the visitor's own network: a private IPv4 address, a name that only such a network knows, or the name of
 * this site's own router: `https://acme-wifi.example.com` (or http) when this page is on `acme.example.com`.
 */
export function isLocalAddress(
	value: unknown,
	here = globalThis.location?.hostname ?? ''
): value is string {
	if (typeof value !== 'string' || !/^https?:\/\/[^\s\\]+$/.test(value)) return false;
	let url: URL;
	try {
		url = new URL(value);
	} catch {
		return false;
	}
	if (url.username || url.password) return false;
	const ip = /^(\d+)\.(\d+)\.\d+\.\d+$/.exec(url.hostname);
	if (ip) {
		const [a, b] = [Number(ip[1]), Number(ip[2])];
		return a === 10 || (a === 192 && b === 168) || (a === 172 && b >= 16 && b <= 31);
	}
	const [name, ...domain] = here.split('.');
	if (domain.length > 1 && !url.port)
		if (url.hostname === `${name}-wifi.${domain.join('.')}`) return true;
	return /^[a-z0-9-]+(\.(lan|local|home))?$/i.test(url.hostname);
}

/** Where a block's button goes, or null when it may not go there. */
export function hrefOf(link: unknown, values: Record<string, string>): string | null {
	const { kind, value, from } = (link ?? {}) as Record<string, unknown>;
	const to = typeof from === 'string' ? values[from] : value;
	if (typeof to !== 'string') return null;
	switch (kind) {
		case 'web':
			return /^https:\/\/[a-z0-9.:-]+([/?#][^\s\\]*)?$/i.test(to) ? to : null;
		case 'phone':
			return /^\+?\d{5,15}$/.test(to) ? `tel:${to}` : null;
		case 'whatsapp':
			return /^\+?\d{5,15}$/.test(to) ? `https://wa.me/${to.replace('+', '')}` : null;
		case 'route':
			return /^\/(?![/\\])[^\s\\]*$/.test(to) ? navHref(to) : null;
		case 'local':
			return isLocalAddress(to) ? to : null;
		default:
			return null;
	}
}

/** The named values after the `#` of an address. Browsers never send that part to a server. */
export function fragmentValues(hash: string, names: string[]): Record<string, string> {
	const params = new URLSearchParams(hash.replace(/^#/, ''));
	return Object.fromEntries(
		names.flatMap((name) => {
			const value = params.get(name);
			return value ? [[name, value.slice(0, 500)]] : [];
		})
	);
}

/** What kind of device this browser says it runs on. One of these words, never the browser's own text. */
export function deviceType(
	agent = navigator.userAgent,
	touchPoints = navigator.maxTouchPoints
): string | undefined {
	if (/iPhone|iPod/.test(agent)) return 'iPhone';
	// An iPad calls itself a Mac, but no Mac has a touch screen.
	if (/iPad/.test(agent) || (/Macintosh/.test(agent) && touchPoints > 1)) return 'iPad';
	if (/Android/.test(agent)) return /Mobile/.test(agent) ? 'Android phone' : 'Android tablet';
	if (/Windows/.test(agent)) return 'Windows PC';
	if (/Macintosh/.test(agent)) return 'Mac';
	return undefined;
}

const REMEMBERED = 'aether_kept_';

/** Keeps short values in this browser's cookies for 24 hours, for a form field with the same `remember`. An empty one is forgotten. */
export function remember(values: unknown): void {
	for (const [name, value] of Object.entries((values ?? {}) as Record<string, unknown>)) {
		if (!/^[a-z_]{1,20}$/.test(name) || typeof value !== 'string' || value.length > 200) continue;
		const secure = location.protocol === 'https:' ? '; Secure' : '';
		document.cookie = `${REMEMBERED}${name}=${encodeURIComponent(value)}; Path=/; Max-Age=${value ? 86400 : 0}; SameSite=Lax${secure}`;
	}
}

export function remembered(name: unknown): string | undefined {
	if (typeof name !== 'string') return undefined;
	const start = `${REMEMBERED}${name}=`;
	const found = document.cookie.split('; ').find((part) => part.startsWith(start));
	try {
		return found && decodeURIComponent(found.slice(start.length));
	} catch {
		return undefined;
	}
}

/** A value as people read it. Empty when there is nothing sensible to show. Bytes say their limit too: `120 MB of 5 GB`. */
export function formatValue(value: string | undefined, format: unknown, of?: string): string {
	if (!value) return '';
	if (format === 'bytes' && Number(of) > 0) {
		const used = formatValue(value, format);
		return used && `${used} of ${formatValue(of, format)}`;
	}
	if (format !== 'duration' && format !== 'bytes') return value;
	const n = Number(value);
	if (!Number.isFinite(n) || n < 0) return '';
	if (format === 'bytes') {
		const [size, unit] = n >= 1e9 ? [n / 1e9, 'GB'] : n >= 1e6 ? [n / 1e6, 'MB'] : [n / 1e3, 'KB'];
		return `${unit === 'KB' ? Math.round(size) : Number(size.toFixed(1))} ${unit}`;
	}
	const units: [number, string][] = [
		[Math.floor(n / 86400), 'd'],
		[Math.floor(n / 3600) % 24, 'h'],
		[Math.floor(n / 60) % 60, 'min'],
		[Math.floor(n) % 60, 's']
	];
	const first = units.findIndex(([count]) => count > 0);
	if (first < 0) return '0 s';
	return units
		.slice(first, first + 2)
		.filter(([count, unit], at) => count > 0 && (at === 0 || unit !== 's'))
		.map(([count, unit]) => `${count} ${unit}`)
		.join(' ');
}

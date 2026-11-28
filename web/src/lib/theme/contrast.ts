/** Colour helpers for the theme editor: any CSS colour to sRGB, hex, and WCAG contrast. */

export type Rgb = [number, number, number];

let context: CanvasRenderingContext2D | null | undefined;
const SENTINEL = '#010203';

/**
 * The sRGB value the browser draws for a CSS colour (`oklch(…)`, `hsl(…)`, a name, hex), or
 * null when it is not a colour (a `var(…)`, a typo) or there is no browser. Alpha is ignored.
 */
export function toRgb(color: string): Rgb | null {
	if (typeof document === 'undefined') return null;
	if (context === undefined) {
		const canvas = document.createElement('canvas');
		canvas.width = canvas.height = 1;
		context = canvas.getContext('2d', { willReadFrequently: true });
	}
	if (!context) return null;
	context.fillStyle = SENTINEL;
	context.fillStyle = color.trim();
	if (context.fillStyle === SENTINEL && color.trim().toLowerCase() !== SENTINEL) return null;
	context.clearRect(0, 0, 1, 1);
	context.fillRect(0, 0, 1, 1);
	const [r, g, b] = context.getImageData(0, 0, 1, 1).data;
	return [r, g, b];
}

export function toHex([r, g, b]: Rgb): string {
	return `#${[r, g, b].map((part) => part.toString(16).padStart(2, '0')).join('')}`;
}

/** WCAG 2 relative luminance of an sRGB colour (0 to 1). */
export function luminance([r, g, b]: Rgb): number {
	const channel = (value: number) => {
		const c = value / 255;
		return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
	};
	return 0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b);
}

/** WCAG 2 contrast ratio between two colours (1 to 21). */
export function contrastRatio(a: Rgb, b: Rgb): number {
	const [light, dark] = [luminance(a), luminance(b)].sort((x, y) => y - x);
	return (light + 0.05) / (dark + 0.05);
}

/** Normal text needs 4.5:1 for WCAG AA; large text and interface parts 3:1. */
export const AA_TEXT = 4.5;

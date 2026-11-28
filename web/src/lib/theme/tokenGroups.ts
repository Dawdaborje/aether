import type { ThemeEdit } from './customizeApi';

/**
 * The theme groups the editor offers beyond colours, radius, fonts and density, described as
 * plain controls. Every value is still checked by the server with the theme file's own rules
 * (`theme_extras.rs`); these lists only decide which controls are drawn.
 */

export interface TokenControl {
	/** Path inside the edit document, e.g. `['shape', 'roles', 'button']`. */
	path: string[];
	label: string;
	/** Allowed values; free text when absent. */
	options?: readonly string[];
	hint?: string;
}

export interface TokenSection {
	group: string;
	title: string;
	description: string;
	controls: TokenControl[];
}

const SHAPE_STEPS = ['xs', 'sm', 'md', 'lg', 'xl', '2xl', '3xl', '4xl'] as const;
const SHAPE_ROLES = [
	'button',
	'field',
	'card',
	'chip',
	'menu',
	'dialog',
	'tooltip',
	'tile',
	'avatar'
] as const;
const TYPE_STEPS = ['xs', 'sm', 'base', 'lg', 'xl', '2xl', '3xl', '4xl', '5xl'] as const;
const TYPE_ROLES = [
	'display',
	'headline',
	'title',
	'heading',
	'subheading',
	'body',
	'label',
	'caption',
	'metric',
	'button',
	'column'
] as const;
const WEIGHTS = ['100', '200', '300', '400', '500', '600', '700', '800', '900'] as const;
const ELEVATION_STEPS = ['2xs', 'xs', 'sm', 'md', 'lg', 'xl', '2xl'] as const;

export const TOKEN_SECTIONS: TokenSection[] = [
	{
		group: 'shape',
		title: 'Corners',
		description:
			'Corner steps as lengths, and which step each kind of element uses (a step name or full).',
		controls: [
			...SHAPE_STEPS.map((step) => ({
				path: ['shape', 'scale', step],
				label: `Step ${step}`,
				hint: 'e.g. 8px'
			})),
			...SHAPE_ROLES.map((role) => ({
				path: ['shape', 'roles', role],
				label: `${role[0].toUpperCase()}${role.slice(1)}`,
				options: ['none', ...SHAPE_STEPS, 'full']
			}))
		]
	},
	{
		group: 'type',
		title: 'Type',
		description: 'Font sizes of the scale, and the size and weight of each kind of text.',
		controls: [
			...TYPE_STEPS.map((step) => ({
				path: ['type', 'scale', step],
				label: `Size ${step}`,
				hint: 'e.g. 0.875rem'
			})),
			...TYPE_ROLES.flatMap((role) => [
				{
					path: ['type', 'roles', role, 'size'],
					label: `${role} size`,
					hint: 'a step or a length'
				},
				{ path: ['type', 'roles', role, 'weight'], label: `${role} weight`, options: WEIGHTS }
			])
		]
	},
	{
		group: 'elevation',
		title: 'Shadows',
		description: 'Each step is none or a shadow list, e.g. 0 1px 2px rgb(0 0 0 / 0.3).',
		controls: ELEVATION_STEPS.map((step) => ({
			path: ['elevation', step],
			label: `Shadow ${step}`,
			hint: 'none'
		}))
	},
	{
		group: 'motion',
		title: 'Motion',
		description: 'Durations up to 2s, and easing curves. Reduced-motion settings always win.',
		controls: [
			{ path: ['motion', 'duration-short'], label: 'Short duration', hint: '150ms' },
			{ path: ['motion', 'duration-medium'], label: 'Medium duration', hint: '250ms' },
			{
				path: ['motion', 'easing-standard'],
				label: 'Standard easing',
				hint: 'cubic-bezier(0.2, 0, 0, 1)'
			},
			{ path: ['motion', 'easing-emphasized'], label: 'Emphasized easing', hint: 'ease-out' }
		]
	},
	{
		group: 'focus',
		title: 'Focus',
		description: 'How the element with keyboard focus is marked.',
		controls: [
			{ path: ['focus', 'width'], label: 'Width', hint: '2px' },
			{ path: ['focus', 'offset'], label: 'Offset', hint: '0px' },
			{ path: ['focus', 'style'], label: 'Style', options: ['ring', 'fill'] }
		]
	},
	{
		group: 'field',
		title: 'Fields',
		description: 'How inputs, selects and pickers are drawn.',
		controls: [
			{ path: ['field', 'style'], label: 'Style', options: ['underline', 'outline', 'filled'] }
		]
	},
	{
		group: 'table',
		title: 'Tables',
		description: 'How lists are drawn.',
		controls: [
			{ path: ['table', 'header'], label: 'Header', options: ['filled', 'plain', 'bold'] },
			{ path: ['table', 'rows'], label: 'Rows', options: ['lines', 'zebra', 'plain'] },
			{ path: ['table', 'density'], label: 'Density', options: ['compact', 'default', 'relaxed'] }
		]
	}
];

/** Controls for the per-app colours of the apps `base.apps` names. */
export function appControls(base: Record<string, unknown> | undefined): TokenSection | null {
	const apps = base?.apps;
	if (!apps || typeof apps !== 'object') return null;
	const names = Object.keys(apps as Record<string, unknown>).sort();
	if (!names.length) return null;
	return {
		group: 'apps',
		title: 'App colours',
		description: 'Colours that replace the theme’s while an app is open.',
		controls: names.flatMap((app) =>
			(['primary', 'header', 'header_foreground'] as const).map((key) => ({
				path: ['apps', app, key],
				label: `${app}: ${key.replace('_', ' ')}`,
				hint: '#0176d3'
			}))
		)
	};
}

function isObject(value: unknown): value is Record<string, unknown> {
	return !!value && typeof value === 'object' && !Array.isArray(value);
}

/** The value at `path`, or undefined. */
export function readPath(root: unknown, path: string[]): unknown {
	let node: unknown = root;
	for (const key of path) {
		if (!isObject(node)) return undefined;
		node = node[key];
	}
	return node;
}

/** A copy of `doc` with `value` at `path`; numbers stay numbers where the theme wants them. */
export function writePath(doc: ThemeEdit, path: string[], value: unknown): ThemeEdit {
	const copy: ThemeEdit = structuredClone(doc ?? {});
	let node: Record<string, unknown> = copy;
	for (const key of path.slice(0, -1)) {
		if (!isObject(node[key])) node[key] = {};
		node = node[key] as Record<string, unknown>;
	}
	node[path[path.length - 1]] = value;
	return copy;
}

/** A copy of `doc` without `path`, dropping objects left empty. */
export function clearPath(doc: ThemeEdit, path: string[]): ThemeEdit {
	const copy: ThemeEdit = structuredClone(doc ?? {});
	const trail: Record<string, unknown>[] = [copy];
	let node: unknown = copy;
	for (const key of path.slice(0, -1)) {
		if (!isObject(node) || !isObject(node[key])) return copy;
		node = node[key];
		trail.push(node as Record<string, unknown>);
	}
	delete (node as Record<string, unknown>)[path[path.length - 1]];
	for (let depth = trail.length - 1; depth > 0; depth--) {
		if (Object.keys(trail[depth]).length) break;
		delete trail[depth - 1][path[depth - 1]];
	}
	return copy;
}

/** The value to store for what was typed into a control. */
export function parseControlValue(control: TokenControl, raw: string): unknown {
	const text = raw.trim();
	if (control.path.at(-1) === 'weight' && /^\d+$/.test(text)) return Number(text);
	return text;
}

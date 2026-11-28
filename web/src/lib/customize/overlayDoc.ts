import type { ModelField, OverlayDocument, OverlayOp } from './overlaysApi';

/**
 * The overlay editor works on plain choices (columns, order, labels, visibility, sections,
 * filters) and turns them into the operations the server checks, and back. Fields are written
 * by their `fld_` id where the model has one, so a plugin can rename a field without breaking
 * the overlay. Ops the editor does not draw (those with `when` conditions, say) are kept as they
 * are.
 */

export interface ColumnChoice {
	field: string;
	label: string;
	visible: boolean;
}

export interface SectionChoice {
	label: string;
	fields: string[];
}

export interface FilterChoice {
	field: string;
	label: string;
	options: string;
}

export type Visibility = 'hide' | 'show';

export interface OverlayChoices {
	/** null leaves the list's columns as the plugins made them. */
	columns: ColumnChoice[] | null;
	sort: { field: string; direction: 'asc' | 'desc' } | null;
	labels: Record<string, string>;
	visibility: Record<string, Visibility>;
	/** null leaves the form's layout alone. */
	sections: SectionChoice[] | null;
	filters: FilterChoice[];
	/** The list's default grouping; null keeps the plugin's. */
	group: string | null;
	/** Defaults on create, by field name. */
	defaults: Record<string, unknown>;
	/** Ops kept as they were. */
	other: OverlayOp[];
}

export const emptyChoices = (): OverlayChoices => ({
	columns: null,
	sort: null,
	labels: {},
	visibility: {},
	sections: null,
	filters: [],
	group: null,
	defaults: {},
	other: []
});

/** Resolves a field reference (id or name) to the field's name, and a name to its reference. */
export class FieldIndex {
	private byRef = new Map<string, ModelField>();

	constructor(public fields: ModelField[]) {
		for (const field of fields) {
			this.byRef.set(field.name, field);
			if (field.id) this.byRef.set(field.id, field);
		}
	}

	name(reference: unknown): string | null {
		return typeof reference === 'string' ? (this.byRef.get(reference)?.name ?? null) : null;
	}

	field(name: string): ModelField | undefined {
		return this.byRef.get(name);
	}

	ref(name: string): string {
		return this.byRef.get(name)?.id ?? name;
	}

	label(name: string): string {
		const field = this.byRef.get(name);
		const label = field?.label ?? '';
		// `%key%` labels are translation keys; the name reads better than the key.
		return label && !/^%.*%$/.test(label) ? label : name.replace(/_/g, ' ');
	}
}

const text = (value: unknown) => (typeof value === 'string' ? value : '');

export function fromDocument(document: OverlayDocument | null, index: FieldIndex): OverlayChoices {
	const choices = emptyChoices();
	for (const op of document?.ops ?? []) {
		const keys = Object.keys(op);
		const name = keys.find((key) => key !== 'when');
		if (!name || 'when' in op || keys.length !== 1) {
			choices.other.push(op);
			continue;
		}
		const body = op[name] as Record<string, unknown> | unknown[];
		switch (name) {
			case 'list_columns': {
				const items = Array.isArray(body) ? body : [];
				choices.columns = items.flatMap((item) => {
					const column = item as Record<string, unknown>;
					const field = index.name(column.field);
					return field
						? [{ field, label: text(column.label), visible: column.visible !== false }]
						: [];
				});
				break;
			}
			case 'list_sort': {
				const sort = body as Record<string, unknown>;
				const field = index.name(sort.field);
				if (field) choices.sort = { field, direction: sort.direction === 'desc' ? 'desc' : 'asc' };
				break;
			}
			case 'set_label': {
				const item = body as Record<string, unknown>;
				const field = index.name(item.field);
				if (field) choices.labels[field] = text(item.label);
				break;
			}
			case 'hide':
			case 'show': {
				const field = index.name((body as Record<string, unknown>).field);
				if (field) choices.visibility[field] = name;
				break;
			}
			case 'form_sections': {
				const items = Array.isArray(body) ? body : [];
				choices.sections = items.map((item) => {
					const section = item as Record<string, unknown>;
					const fields = Array.isArray(section.fields) ? section.fields : [];
					return {
						label: text(section.label),
						fields: fields.map((f) => index.name(f)).filter((f): f is string => !!f)
					};
				});
				break;
			}
			case 'add_filter': {
				const item = body as Record<string, unknown>;
				const field = index.name(item.field);
				if (field)
					choices.filters.push({ field, label: text(item.label), options: text(item.options) });
				break;
			}
			case 'list_group': {
				const field = index.name((body as Record<string, unknown>).field);
				if (field) choices.group = field;
				break;
			}
			case 'set_default': {
				const item = body as Record<string, unknown>;
				const field = index.name(item.field);
				if (field) choices.defaults[field] = item.value;
				break;
			}
			default:
				choices.other.push(op);
		}
	}
	return choices;
}

export function toDocument(choices: OverlayChoices, index: FieldIndex): OverlayDocument {
	const ops: OverlayOp[] = [];
	if (choices.columns) {
		ops.push({
			list_columns: choices.columns.map((column) => {
				const out: Record<string, unknown> = { field: index.ref(column.field) };
				if (column.label.trim()) out.label = column.label.trim();
				if (!column.visible) out.visible = false;
				return out;
			})
		});
	}
	if (choices.sort) {
		ops.push({
			list_sort: { field: index.ref(choices.sort.field), direction: choices.sort.direction }
		});
	}
	for (const [field, label] of Object.entries(choices.labels)) {
		if (label.trim()) ops.push({ set_label: { field: index.ref(field), label: label.trim() } });
	}
	for (const [field, visibility] of Object.entries(choices.visibility)) {
		ops.push({ [visibility]: { field: index.ref(field) } });
	}
	if (choices.sections) {
		ops.push({
			form_sections: choices.sections.map((section) => ({
				label: section.label.trim(),
				fields: section.fields.map((field) => index.ref(field))
			}))
		});
	}
	for (const filter of choices.filters) {
		const out: Record<string, unknown> = { field: index.ref(filter.field) };
		if (filter.label.trim()) out.label = filter.label.trim();
		if (filter.options.trim()) out.options = filter.options.trim();
		ops.push({ add_filter: out });
	}
	if (choices.group) ops.push({ list_group: { field: index.ref(choices.group) } });
	for (const [field, value] of Object.entries(choices.defaults)) {
		if (value !== '' && value !== undefined && value !== null)
			ops.push({ set_default: { field: index.ref(field), value } });
	}
	ops.push(...choices.other);
	return { schema_version: 1, ops };
}

/** Move the item at `index` by `delta` places; a copy. */
/** The value to store for what was typed as a default of `field`. */
export function defaultValue(field: ModelField | undefined, raw: string): unknown {
	const text = raw.trim();
	if (!field || text === '') return text;
	if (['int', 'integer', 'decimal', 'float', 'number', 'money', 'currency'].includes(field.type)) {
		const number = Number(text);
		return Number.isFinite(number) ? number : text;
	}
	if (field.type === 'bool' || field.type === 'boolean') return text === 'true';
	return text;
}

/** Field types the editor offers a default for (the server checks the value). */
export const DEFAULTABLE = [
	'string',
	'text',
	'email',
	'url',
	'phone',
	'select',
	'int',
	'integer',
	'decimal',
	'float',
	'number',
	'money',
	'currency',
	'bool',
	'boolean',
	'date'
];

export function move<T>(items: T[], index: number, delta: number): T[] {
	const to = index + delta;
	if (to < 0 || to >= items.length) return items;
	const copy = [...items];
	const [item] = copy.splice(index, 1);
	copy.splice(to, 0, item);
	return copy;
}

/** Map a problem's pointer (`/document/ops/3/...`) to the op name it is about. */
export function opOfProblem(path: string, document: OverlayDocument): string | null {
	const match = /^\/document\/ops\/(\d+)/.exec(path);
	if (!match) return null;
	const op = document.ops[Number(match[1])];
	return op ? (Object.keys(op).find((key) => key !== 'when') ?? null) : null;
}

/** What a served page tree shows, for the preview: list columns and form groups. */
export interface TreeSummary {
	columns: { field: string; label: string }[];
	order: string | null;
	filters: string[];
	groups: { title: string; fields: { field: string; label: string }[] }[];
}

type Node = Record<string, unknown> & { children?: Node[] };

function firstView(node: Node, kind: string): Node | null {
	if (node.type === 'view' && (node.viewType === kind || node.view_type === kind)) return node;
	for (const child of node.children ?? []) {
		const found = firstView(child, kind);
		if (found) return found;
	}
	return null;
}

export function summarize(tree: Record<string, unknown>, index: FieldIndex): TreeSummary {
	const root = tree as Node;
	const list = firstView(root, 'list');
	const form = firstView(root, 'form');
	const labelOf = (node: Node, field: string) =>
		text(node.label) || text(node.modelLabel) || index.label(field);
	const columnsNode = list?.children?.find((child) => child.type === 'columns');
	const columns = (columnsNode?.children ?? []).map((column) => {
		const field = text(column.field) || text(column.name);
		return { field, label: labelOf(column, field) };
	});
	const filters = (list?.children ?? [])
		.filter((child) => child.type === 'filter')
		.map((child) => text(child.label) || index.label(text(child.field)));
	const groups: TreeSummary['groups'] = [];
	const loose: TreeSummary['groups'][number] = { title: '', fields: [] };
	const walk = (node: Node, group: TreeSummary['groups'][number]) => {
		for (const child of node.children ?? []) {
			if (child.type === 'group') {
				const next = { title: text(child.title) || text(child.label), fields: [] };
				groups.push(next);
				walk(child, next);
			} else if (child.type === 'field') {
				const field = text(child.name) || text(child.field);
				group.fields.push({ field, label: labelOf(child, field) });
			} else {
				walk(child, group);
			}
		}
	};
	if (form) walk(form, loose);
	if (loose.fields.length) groups.unshift(loose);
	return {
		columns,
		order: list ? text(list.default_order) || text(list.defaultOrder) || null : null,
		filters,
		groups
	};
}

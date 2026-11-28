import { describe, expect, it } from 'vite-plus/test';
import {
	FieldIndex,
	defaultValue,
	emptyChoices,
	fromDocument,
	move,
	summarize,
	toDocument
} from './overlayDoc';
import type { ModelField } from './overlaysApi';

const field = (name: string, id: string | null, extra: Partial<ModelField> = {}): ModelField => ({
	id,
	name,
	label: null,
	type: 'string',
	required: false,
	has_default: false,
	read_only: false,
	sortable: true,
	groupable: true,
	...extra
});

const index = new FieldIndex([
	field('title', 'fld_title', { label: 'Title' }),
	field('stage', 'fld_stage', { label: '%stage%' }),
	field('notes', null)
]);

describe('overlay documents', () => {
	it('round-trips every choice the editor draws, writing ids', () => {
		const choices = {
			...emptyChoices(),
			columns: [
				{ field: 'stage', label: 'Phase', visible: true },
				{ field: 'title', label: '', visible: false }
			],
			sort: { field: 'title', direction: 'desc' as const },
			labels: { notes: 'Remarks' },
			visibility: { notes: 'hide' as const },
			sections: [{ label: 'Main', fields: ['title', 'notes'] }],
			filters: [{ field: 'stage', label: 'Stage', options: 'new,won' }],
			group: 'stage',
			defaults: { stage: 'new', title: 'Untitled' }
		};
		const document = toDocument(choices, index);
		expect(document.ops[0]).toEqual({
			list_columns: [
				{ field: 'fld_stage', label: 'Phase' },
				{ field: 'fld_title', visible: false }
			]
		});
		expect(document.ops).toContainEqual({ hide: { field: 'notes' } });
		expect(fromDocument(document, index)).toEqual(choices);
	});

	it('keeps ops it does not draw', () => {
		const kept = { when: [{ role: 'sales.manager' }], hide: { field: 'notes' } };
		const choices = fromDocument({ ops: [kept, { teleport: {} }] }, index);
		expect(choices.other).toHaveLength(2);
		expect(toDocument(choices, index).ops).toEqual([kept, { teleport: {} }]);
	});

	it('drops references to fields the model no longer has', () => {
		const choices = fromDocument(
			{ ops: [{ set_label: { field: 'fld_gone', label: 'x' } }] },
			index
		);
		expect(choices.labels).toEqual({});
	});

	it('reads defaults as the field type wants them', () => {
		expect(defaultValue(field('n', null, { type: 'decimal' }), '12.5')).toBe(12.5);
		expect(defaultValue(field('b', null, { type: 'bool' }), 'true')).toBe(true);
		expect(defaultValue(field('s', null), ' x ')).toBe('x');
	});

	it('moves items within bounds', () => {
		expect(move([1, 2, 3], 0, 1)).toEqual([2, 1, 3]);
		expect(move([1, 2, 3], 0, -1)).toEqual([1, 2, 3]);
	});

	it('labels fields readably', () => {
		expect(index.label('title')).toBe('Title');
		expect(index.label('stage')).toBe('stage');
	});

	it('summarizes a served page', () => {
		const tree = {
			type: 'page',
			children: [
				{
					type: 'view',
					viewType: 'list',
					default_order: '-title',
					children: [
						{ type: 'columns', children: [{ type: 'column', field: 'title', label: 'Name' }] },
						{ type: 'filter', field: 'stage' }
					]
				},
				{
					type: 'view',
					viewType: 'form',
					children: [
						{ type: 'field', name: 'stage' },
						{ type: 'group', title: 'Main', children: [{ type: 'field', name: 'title' }] }
					]
				}
			]
		};
		const summary = summarize(tree, index);
		expect(summary.columns).toEqual([{ field: 'title', label: 'Name' }]);
		expect(summary.order).toBe('-title');
		expect(summary.filters).toEqual(['stage']);
		expect(summary.groups.map((g) => g.title)).toEqual(['', 'Main']);
	});
});

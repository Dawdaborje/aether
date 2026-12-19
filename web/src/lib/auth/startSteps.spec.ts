import { describe, expect, it } from 'vite-plus/test';
import { choose, complete, firstAnswers, follow, type StartStep } from './startSteps';

const field = { type: 'text', required: true } as const;
const steps: StartStep[] = [
	{
		id: 'about',
		title: '',
		words: '',
		fields: [
			{ ...field, id: 'name', label: 'Name' },
			{
				...field,
				id: 'type',
				label: 'Type',
				type: 'choice',
				options: [{ id: 'shop', label: 'Shop' }],
				sets: { shop: { apps: ['books'] } }
			}
		]
	},
	{
		id: 'apps',
		title: '',
		words: '',
		fields: [
			{ ...field, id: 'apps', label: 'Apps', type: 'choices', required: false, default: ['chat'] }
		]
	},
	{
		id: 'company.home',
		title: '',
		words: '',
		when: { field: 'apps', any: ['books'] },
		fields: [
			{ ...field, id: 'company.country', label: 'Country' },
			{
				...field,
				id: 'company.region',
				label: 'Region',
				when: { field: 'company.country', any: ['GM'] }
			}
		]
	}
];
const ids = (answers: Record<string, unknown>) =>
	follow(steps, answers).steps.map((step) => step.id);

describe('start steps', () => {
	it('asks what the answers so far call for', () => {
		const first = firstAnswers(steps);
		expect(first).toEqual({ apps: ['chat'] });
		expect(ids(first)).toEqual(['about', 'apps']);
		const picked = choose(first, steps[0].fields[1], 'shop');
		expect(picked).toEqual({ apps: ['books'], type: 'shop' });
		expect(ids(picked)).toEqual(['about', 'apps', 'company.home']);
	});

	it('leaves out answers to questions that are not asked', () => {
		const answers = { apps: ['books'], 'company.country': 'SE', 'company.region': 'x' };
		expect(follow(steps, answers).given).toEqual({ apps: ['books'], 'company.country': 'SE' });
		expect(follow(steps, { ...answers, apps: [] }).given).toEqual({ apps: [] });
	});

	it('goes on only once what is needed is answered', () => {
		expect(complete(steps[0], { name: ' ', type: 'shop' })).toBe(false);
		expect(complete(steps[0], { name: 'Kora', type: 'shop' })).toBe(true);
		expect(complete(steps[1], {})).toBe(true);
	});
});

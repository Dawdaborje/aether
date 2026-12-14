import { describe, expect, it } from 'vite-plus/test';
import { bars, dayOf, shift, ticks } from './gantt';

describe('gantt days', () => {
	it('moves a value and keeps how it was written', () => {
		expect(shift('2026-12-31', 1)).toBe('2027-01-01');
		expect(shift('2026-03-01T09:30:00Z', -1)).toBe('2026-02-28T09:30:00.000Z');
		expect(dayOf('nonsense')).toBeNull();
	});

	it('orders children under their parent and never ends before the start', () => {
		const out = bars([
			{ id: 'b', parent: 'a', start: '2026-01-05', end: '2026-01-01', progress: 140 },
			{ id: 'a', start: '2026-01-01', end: '2026-01-09' },
			{ id: 'x', end: '2026-01-09' }
		]);
		expect(out.map((b) => [b.id, b.depth])).toEqual([
			['a', 0],
			['b', 1]
		]);
		expect(out[1].end).toBe(out[1].start);
		expect(out[1].progress).toBe(100);
	});

	it('marks weeks on Mondays and months on the first', () => {
		const from = dayOf('2026-01-01')!;
		const to = dayOf('2026-02-02')!;
		expect(ticks(from, to, 'month').map((t) => t.day - from)).toEqual([0, 31]);
		expect(ticks(from, to, 'week')[0].day - from).toBe(4);
	});
});

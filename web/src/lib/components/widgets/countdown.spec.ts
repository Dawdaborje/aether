import { describe, expect, it } from 'vite-plus/test';
import { countdown, isMoment } from './countdown';

describe('countdown', () => {
	const now = Date.parse('2026-12-27T20:00:00Z');
	it('counts down to a moment', () => {
		expect(countdown('2026-12-27T20:09:05Z', now)).toBe('9:05');
		expect(countdown('2026-12-27T20:00:07Z', now)).toBe('0:07');
		expect(countdown('2026-12-28T19:14:05Z', now)).toBe('23:14:05');
		expect(countdown('2026-12-29T23:14:05Z', now)).toBe('2 d 03:14:05');
		expect(countdown('2026-12-27T20:00:00Z', now)).toBe('Ended');
		expect(countdown('2026-12-26T20:00:00Z', now)).toBe('Ended');
	});
	it('takes only a full date and time for a moment', () => {
		expect(isMoment('2026-12-27T20:00:00Z')).toBe(true);
		for (const other of ['10 min', 'Unlimited', '2026', '', null, 5, '2026-99-99T00:00:00Z'])
			expect(isMoment(other)).toBe(false);
	});
});

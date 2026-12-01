import { describe, expect, it } from 'vite-plus/test';
import { mantleHealth } from './health';

const stats = (hits: number, misses: number, used = 10, max = 100) => ({
	hits,
	misses,
	bytes_used: used,
	bytes_max: max
});

describe('mantleHealth', () => {
	it('waits for enough traffic before judging', () => {
		expect(mantleHealth(stats(10, 89)).title).toBe('Warming up');
	});

	it('reports nearly full memory before a low hit rate', () => {
		const health = mantleHealth(stats(10, 990, 95, 100));
		expect(health.title).toBe('Nearly full');
		expect(health.tone).toBe('warn');
	});

	it('flags a low hit rate', () => {
		expect(mantleHealth(stats(50, 50)).title).toBe('Often missing');
	});

	it('says working well with the rate', () => {
		const health = mantleHealth(stats(94, 6));
		expect(health.tone).toBe('good');
		expect(health.detail).toContain('94%');
	});

	it('treats a zero memory limit as empty, not full', () => {
		expect(mantleHealth(stats(100, 0, 5, 0)).title).toBe('Working well');
	});
});

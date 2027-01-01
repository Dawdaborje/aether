import { describe, expect, it } from 'vite-plus/test';
import { cluster, fit, project, ring, tiles, unproject } from './map';

describe('map maths', () => {
	it('puts what stands around a marker in rings that do not touch', () => {
		const spots = ring(76);
		expect(spots).toHaveLength(76);
		for (const [i, a] of spots.entries())
			for (const b of spots.slice(i + 1))
				expect(Math.hypot(a.x - b.x, a.y - b.y)).toBeGreaterThan(28);
	});

	it('projects there and back', () => {
		expect(project(0, 0, 0)).toEqual({ x: 128, y: 128 });
		const back = unproject(project(9.05, 7.49, 10), 10);
		expect(back.lat).toBeCloseTo(9.05, 6);
		expect(back.lon).toBeCloseTo(7.49, 6);
	});

	it('fits far places further out than near ones, and groups what is close', () => {
		const lagos = { lat: 6.45, lon: 3.39 };
		const abuja = { lat: 9.06, lon: 7.49 };
		const near = { lat: 6.451, lon: 3.391 };
		expect(fit([lagos, abuja], 600, 400).zoom).toBeLessThan(fit([lagos, near], 600, 400).zoom);
		expect(cluster([lagos, near, abuja], 6).map((c) => c.items.length)).toEqual([2, 1]);
	});

	it('wraps tiles east to west and stops at the poles', () => {
		const out = tiles({ x: -100, y: -10 }, 300, 100, 1);
		expect(out.map((t) => t.src)).toEqual(['/api/map/tiles/1/1/0', '/api/map/tiles/1/0/0']);
	});
});

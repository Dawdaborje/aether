import type { MantleSystemStats } from './api';

export type MantleHealth = { tone: 'good' | 'warn' | 'idle'; title: string; detail: string };

/** Below this many lookups the hit rate says nothing yet. */
const MIN_LOOKUPS = 100;

/** One plain sentence on how the cache is doing, worst problem first. */
export function mantleHealth(
	system: Pick<MantleSystemStats, 'hits' | 'misses' | 'bytes_used' | 'bytes_max'>
): MantleHealth {
	const lookups = system.hits + system.misses;
	if (lookups < MIN_LOOKUPS)
		return {
			tone: 'idle',
			title: 'Warming up',
			detail: 'Not enough traffic yet to judge. The numbers fill in as people use the app.'
		};
	const used = system.bytes_max ? Math.min(100, (system.bytes_used / system.bytes_max) * 100) : 0;
	const rate = Math.round((system.hits / lookups) * 100);
	if (used > 90)
		return {
			tone: 'warn',
			title: 'Nearly full',
			detail: `Memory is ${Math.round(used)}% full, so older data is being dropped to make room. Consider raising the memory limit.`
		};
	if (rate < 60)
		return {
			tone: 'warn',
			title: 'Often missing',
			detail: `Only ${rate}% of lookups were answered from memory; the rest went to the database.`
		};
	return {
		tone: 'good',
		title: 'Working well',
		detail: `${rate}% of lookups were answered from memory instead of the database.`
	};
}

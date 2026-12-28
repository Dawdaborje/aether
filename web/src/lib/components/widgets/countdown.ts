/** Is this a moment to count down to? Any other text in a countdown column is shown as it is. */
export function isMoment(value: unknown): value is string {
	return (
		typeof value === 'string' && /^\d{4}-\d\d-\d\dT/.test(value) && !Number.isNaN(Date.parse(value))
	);
}

/** The time from `now` (ms) until `until`: `9:05`, `23:14:05` or `2 d 03:14:05`; `Ended` once it has passed. */
export function countdown(until: string, now: number): string {
	const left = Math.ceil((Date.parse(until) - now) / 1000);
	if (left <= 0) return 'Ended';
	const two = (n: number) => String(n).padStart(2, '0');
	const [days, hours, minutes] = [
		Math.floor(left / 86400),
		Math.floor(left / 3600) % 24,
		Math.floor(left / 60) % 60
	];
	const rest = `${two(minutes)}:${two(left % 60)}`;
	if (days > 0) return `${days} d ${two(hours)}:${rest}`;
	return hours > 0 ? `${hours}:${rest}` : `${minutes}:${two(left % 60)}`;
}

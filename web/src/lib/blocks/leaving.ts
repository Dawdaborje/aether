/**
 * Waits while the browser is on its way to another address. The page stays usable until the new one answers, and a second
 * tap would ask for it twice. Ends when the visitor comes back, or after `wait` when nothing answered, to try again.
 */
export const leaving = (wait = 15_000): Promise<void> =>
	new Promise((done) => {
		const end = () => {
			clearTimeout(timer);
			removeEventListener('pageshow', end);
			done();
		};
		const timer = setTimeout(end, wait);
		addEventListener('pageshow', end);
	});

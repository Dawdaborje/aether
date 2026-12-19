const format = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' });

/** A moment as this person writes dates, in their time zone. */
export const formatDateTime = (iso: string): string => {
	const at = new Date(iso);
	return Number.isNaN(at.getTime()) ? '' : format.format(at);
};

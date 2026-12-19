import { notificationsStore } from '$lib/notifications/notificationsStore.svelte';
import { approvalsApi } from './api';

/** Which record a live `approvals` event is about. */
export interface ApprovalEvent {
	plugin: string;
	model: string;
	/** `table:key`. */
	id: string;
}

/**
 * Call `listener` when a request changed, soon after the last of a burst: every open page hears
 * every change in the organization. Returns the function that stops it.
 */
export function onApprovals(
	listener: () => void,
	about: (event: ApprovalEvent) => boolean = () => true
): () => void {
	let timer: ReturnType<typeof setTimeout> | undefined;
	const stop = notificationsStore.onEvent((event) => {
		if (event.plugin !== 'approvals' || !about(event.payload as ApprovalEvent)) return;
		clearTimeout(timer);
		timer = setTimeout(listener, 250);
	});
	return () => {
		clearTimeout(timer);
		stop();
	};
}

/** How many requests wait on the person, for the count in the top bar. */
class ApprovalsStore {
	count = $state(0);

	async load(): Promise<void> {
		const answer = await approvalsApi.count();
		if (answer.ok && answer.data) this.count = answer.data.count;
	}
}

export const approvalsStore = new ApprovalsStore();

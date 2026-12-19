<script lang="ts">
	import { Badge } from '$lib/components/ui/badge';
	import { m } from '$lib/paraglide/messages';
	import type { ApprovalState } from './api';

	let { state }: { state: ApprovalState } = $props();

	const labels: Record<ApprovalState, () => string> = {
		open: m.approvals_state_open,
		stuck: m.approvals_state_stuck,
		approved: m.approvals_state_approved,
		rejected: m.approvals_state_rejected,
		withdrawn: m.approvals_state_withdrawn,
		failed: m.approvals_state_failed
	};
</script>

<Badge
	variant={['rejected', 'stuck', 'failed'].includes(state)
		? 'destructive'
		: state === 'withdrawn'
			? 'secondary'
			: 'default'}>{labels[state]()}</Badge
>

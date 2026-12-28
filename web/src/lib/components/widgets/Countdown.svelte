<script lang="ts">
	import { countdown } from './countdown';

	let { until }: { until: string } = $props();
	let now = $state(Date.now());

	$effect(() => {
		const timer = setInterval(() => (now = Date.now()), 1000);
		return () => clearInterval(timer);
	});
</script>

<span class="whitespace-nowrap tabular-nums">{countdown(until, now)}</span>

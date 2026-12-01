<script lang="ts">
	/** Neutral first-paint while session / org / theme load — no app chrome. */
	import logo from '$lib/assets/favicon.svg';
</script>

<div
	class="flex min-h-screen w-full flex-col items-center justify-center bg-background px-6"
	aria-busy="true"
	role="status"
>
	<div class="flex animate-in flex-col items-center gap-6 duration-500 fade-in-0">
		<img src={logo} alt="" class="size-14 motion-safe:animate-pulse" />
		<div class="h-0.5 w-24 overflow-hidden rounded-full bg-muted">
			<div
				class="h-full w-1/3 animate-[loading_1.1s_ease-in-out_infinite] rounded-full bg-primary"
			></div>
		</div>
	</div>
	<span class="sr-only">Loading</span>
</div>

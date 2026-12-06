<script lang="ts">
	import { resolve } from '$app/paths';
	import AppIcon from '$lib/icons/AppIcon.svelte';

	/** The full-screen layout shown while the server builds the installation. */
	let { stage = 0, finished = false }: { stage?: number; finished?: boolean } = $props();

	// Keep in step with `STAGES` in aether/src/server/setup.rs.
	const labels = [
		'Preparing the database',
		'Creating your organization',
		'Installing plugins',
		'Connecting bridges',
		'Finishing up'
	];
	// `stage` counts the steps begun: the one before it is done, that one is running.
	const current = $derived(finished ? labels.length : Math.min(stage, labels.length - 1));
	const percent = $derived(finished ? 100 : Math.round(((current + 0.5) / labels.length) * 100));

	// SMIL ignores the OS motion setting, so the moving parts are left out when it asks for less.
	const still =
		typeof matchMedia !== 'undefined' && matchMedia('(prefers-reduced-motion: reduce)').matches;
	// A figure of eight: two loops the bird flies through, one after the other.
	const flight =
		'M320,170 C400,60 520,60 520,170 C520,280 400,280 320,170 C240,60 120,60 120,170 C120,280 240,280 320,170 Z';
	const trail = [0.35, 0.7, 1.05, 1.4];
</script>

<div
	data-part="setup.progress"
	role="status"
	aria-live="polite"
	class="fixed inset-0 z-40 flex flex-col items-center justify-center gap-8 overflow-hidden bg-[#050a1a] px-6 text-[#f4f4f4]"
	style="background-image: url({resolve(
		'/aether-sky.svg'
	)}); background-size: cover; background-position: center;"
>
	<svg viewBox="0 0 640 340" class="w-full max-w-xl" aria-hidden="true">
		<defs>
			<radialGradient id="sp-glow" cx="50%" cy="50%" r="50%">
				<stop offset="0%" stop-color="#78a9ff" stop-opacity="0.45" />
				<stop offset="100%" stop-color="#78a9ff" stop-opacity="0" />
			</radialGradient>
		</defs>
		<ellipse cx="320" cy="170" rx="300" ry="150" fill="url(#sp-glow)" />
		<path
			d={flight}
			fill="none"
			stroke="#a6c8ff"
			stroke-opacity="0.28"
			stroke-width="1.5"
			stroke-dasharray="3 9"
			stroke-linecap="round"
		>
			{#if !still}
				<animate
					attributeName="stroke-dashoffset"
					from="0"
					to="-48"
					dur="2.4s"
					repeatCount="indefinite"
				/>
			{/if}
		</path>

		{#if !still}
			<!-- data the bird carries: a short trail of bits that follow it round the loop -->
			{#each trail as lag, index (lag)}
				<circle
					r={4 - index * 0.7}
					fill={index % 2 ? '#78a9ff' : '#ff9f1a'}
					opacity={0.85 - index * 0.18}
				>
					<animateMotion dur="9s" begin="{lag * -0.35}s" repeatCount="indefinite" path={flight} />
				</circle>
			{/each}
		{/if}

		<g>
			{#if !still}
				<animateMotion dur="9s" repeatCount="indefinite" path={flight} />
			{:else}
				<g transform="translate(320 170)"></g>
			{/if}
			<g transform="translate(-44 -44)">
				<image href={resolve('/logo.svg')} width="88" height="88">
					{#if !still}
						<!-- a gentle tilt and bob, as if it were flapping along -->
						<animateTransform
							attributeName="transform"
							type="rotate"
							values="-7 44 44;7 44 44;-7 44 44"
							dur="1.4s"
							repeatCount="indefinite"
						/>
					{/if}
				</image>
			</g>
		</g>
	</svg>

	<div class="w-full max-w-sm space-y-6">
		<div class="space-y-2 text-center">
			<h1 class="text-3xl font-light tracking-tight">
				{finished ? "You're all set" : 'Setting up your workspace'}
			</h1>
			<p class="text-sm text-[#c6c6c6]">
				{finished ? 'Taking you in…' : 'This takes a few seconds. You can reload; it keeps going.'}
			</p>
		</div>

		<div class="h-1 w-full bg-white/15" aria-hidden="true">
			<div class="h-full bg-primary transition-all duration-700" style="width: {percent}%"></div>
		</div>

		<ol class="space-y-3">
			{#each labels as label, index (label)}
				{@const done = index < current}
				{@const active = index === current && !finished}
				<li
					class="flex items-center gap-3 text-sm {done || active
						? 'text-[#f4f4f4]'
						: 'text-[#8d8d8d]'}"
					aria-current={active ? 'step' : undefined}
				>
					<span
						class="grid size-6 shrink-0 place-items-center rounded-full border {done
							? 'border-primary bg-primary text-primary-foreground'
							: active
								? 'border-[#f4f4f4]'
								: 'border-[#525252]'}"
					>
						{#if done}
							<AppIcon name="check" size={14} />
						{:else if active}
							<span class="size-2 rounded-full bg-[#f4f4f4] {still ? '' : 'animate-pulse'}"></span>
						{/if}
					</span>
					{label}
				</li>
			{/each}
		</ol>
	</div>
</div>

<script lang="ts">
	import { colorOf, inkOn } from './safe';
	import type { Block } from './tree';

	/** A small moving picture behind a heading. Only `transform` and `opacity` move, for slow phones; it stands still for who asks for that. */
	let { block }: { block: Block } = $props();

	const SCENES = [
		'snow',
		'fireworks',
		'lanterns',
		'confetti',
		'stars',
		'sparkles',
		'balloons',
		'hearts'
	];
	const scene = $derived(SCENES.find((s) => s === block.scene));
	const color = $derived(colorOf(block.color));
	const pieces = Array.from({ length: 16 }, (_, i) => i);
</script>

{#if scene}
	<div class="scene {scene}" style:background={color} style:color={color && inkOn(color)}>
		{#each pieces as i (i)}
			<i
				aria-hidden="true"
				style:left="{(i * 37 + 5) % 100}%"
				style:top="{(i * 53 + 12) % 90}%"
				style:animation-delay="{-((i * 1.7) % 9)}s"
			></i>
		{/each}
		{#if typeof block.text === 'string' && block.text}<h2>{block.text}</h2>{/if}
	</div>
{/if}

<style>
	.scene {
		position: relative;
		display: flex;
		align-items: center;
		justify-content: center;
		min-height: 9rem;
		margin-inline: -1.5rem;
		padding: 1.5rem;
		overflow: hidden;
		background: var(--b-accent);
		color: var(--b-on-accent);
		text-align: center;
	}
	/* Joined to the header above it. */
	:global(.band) + .scene {
		margin-top: -1.5rem;
	}
	h2 {
		position: relative;
		margin: 0;
		font-size: 2rem;
		font-weight: 800;
		line-height: 1.2;
		white-space: pre-line;
		overflow-wrap: anywhere;
	}
	i {
		position: absolute;
		width: 6px;
		height: 6px;
		border-radius: 50%;
		background: currentColor;
		opacity: 0.8;
		animation: fall 9s linear infinite;
	}
	i:nth-child(3n) {
		width: 9px;
		height: 9px;
	}
	.confetti i {
		width: 7px;
		height: 12px;
		border-radius: 1px;
		background: #f5b942;
		animation: tumble 7s linear infinite;
	}
	.confetti i:nth-child(3n) {
		background: currentColor;
	}
	.confetti i:nth-child(3n + 1) {
		background: var(--b-accent2, var(--b-accent));
	}
	.lanterns i {
		width: 14px;
		height: 20px;
		border: 1px solid currentColor;
		border-radius: 40%;
		background: #f5b942;
		box-shadow: 0 0 14px 3px rgb(245 185 66 / 0.6);
		animation: rise 16s linear infinite;
	}
	.stars i {
		animation: twinkle 2.5s ease-in-out infinite alternate;
	}
	.fireworks i {
		width: 4px;
		height: 4px;
		box-shadow:
			0 -28px,
			20px -20px,
			28px 0,
			20px 20px,
			0 28px,
			-20px 20px,
			-28px 0,
			-20px -20px;
		animation: burst 3s ease-out infinite;
	}
	.fireworks i:nth-child(3n) {
		color: #f472b6;
	}
	.fireworks i:nth-child(3n + 1) {
		color: #67e8f9;
	}
	.fireworks i:nth-child(n + 8) {
		display: none;
	}
	.balloons i {
		width: 20px;
		height: 25px;
		border: 1px solid currentColor;
		background: #f87171;
		animation: rise 13s linear infinite;
		&::after {
			content: '';
			position: absolute;
			top: 100%;
			left: 50%;
			height: 14px;
			border-left: 1px solid currentColor;
		}
	}
	.balloons i:nth-child(3n) {
		background: #60a5fa;
	}
	.balloons i:nth-child(3n + 1) {
		background: #fbbf24;
	}
	.hearts i {
		background: none;
		animation: rise 14s linear infinite;
		&::before {
			content: '\2665\FE0E';
			color: #fda4af;
			font: 22px/1 sans-serif;
		}
	}
	/* Sparkles: a scene of their own, and a few in every other one. */
	.sparkles i:nth-child(n),
	.scene i:nth-child(5n) {
		display: block;
		width: 16px;
		height: 16px;
		border: 0;
		border-radius: 0;
		background: currentColor;
		box-shadow: none;
		color: inherit;
		clip-path: polygon(50% 0, 58% 42%, 100% 50%, 58% 58%, 50% 100%, 42% 58%, 0 50%, 42% 42%);
		animation: sparkle 3s ease-in-out infinite;
	}
	.scene i:nth-child(5n)::before,
	.scene i:nth-child(5n)::after {
		content: none;
	}
	@keyframes sparkle {
		0%,
		100% {
			opacity: 0;
			transform: scale(0.2);
		}
		50% {
			opacity: 1;
			transform: scale(1) rotate(45deg);
		}
	}
	@keyframes fall {
		from {
			transform: translateY(-12rem);
		}
		to {
			transform: translateY(12rem);
		}
	}
	@keyframes tumble {
		from {
			transform: translateY(-12rem) rotate(0);
		}
		to {
			transform: translateY(12rem) rotate(720deg);
		}
	}
	@keyframes rise {
		from {
			transform: translateY(12rem);
		}
		to {
			transform: translateY(-12rem);
		}
	}
	@keyframes twinkle {
		to {
			opacity: 0.15;
		}
	}
	@keyframes burst {
		from {
			opacity: 1;
			transform: scale(0);
		}
		60% {
			opacity: 1;
		}
		to {
			opacity: 0;
			transform: scale(1.4);
		}
	}
	@media (prefers-reduced-motion: reduce) {
		.scene i:nth-child(n) {
			animation: none;
		}
	}
	@media (max-width: 30rem) {
		.scene {
			min-height: 7rem;
		}
		:global(.band) + .scene {
			margin-top: -0.5rem;
		}
	}
</style>

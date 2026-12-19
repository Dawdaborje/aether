<script lang="ts">
	/**
	 * An icon that came as SVG markup, in the colour of the text around it. Drawn as a mask, so the markup is never part
	 * of the page and cannot do anything, also before the server has checked it.
	 */
	let { svg, class: className = 'size-6' }: { svg: string; class?: string } = $props();
	// Pasted markup often lacks the namespace, and a picture without it is not drawn.
	const whole = $derived(
		svg.includes('xmlns=') ? svg : svg.replace('<svg', '<svg xmlns="http://www.w3.org/2000/svg"')
	);
	const mask = $derived(
		`url("data:image/svg+xml,${encodeURIComponent(whole)}") center / contain no-repeat`
	);
</script>

<span
	class="inline-block shrink-0 bg-current {className}"
	style:mask
	style:-webkit-mask={mask}
	aria-hidden="true"
></span>

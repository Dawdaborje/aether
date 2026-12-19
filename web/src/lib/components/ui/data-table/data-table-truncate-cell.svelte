<script lang="ts">
	let { text }: { text: string } = $props();
</script>

<span class="block max-w-md truncate" title={text}>{text}</span>

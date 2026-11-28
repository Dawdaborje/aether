<script lang="ts">
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import * as Tabs from '$lib/components/ui/tabs';
	import { m } from '$lib/paraglide/messages';

	let { children } = $props();

	const tab = $derived(page.route.id === '/(app)/(system)/manuals/glossary' ? 'glossary' : 'manuals');

	function pick(value: string) {
		void goto(resolve(value === 'glossary' ? '/manuals/glossary' : '/manuals'));
	}
</script>

<div class="mx-auto w-full max-w-4xl px-4 py-4 md:px-6">
	<Tabs.Root value={tab} onValueChange={pick} class="mb-4">
		<Tabs.List variant="line">
			<Tabs.Trigger value="manuals">{m.manuals_tab_manuals()}</Tabs.Trigger>
			<Tabs.Trigger value="glossary">{m.manuals_tab_glossary()}</Tabs.Trigger>
		</Tabs.List>
	</Tabs.Root>
	{@render children()}
</div>

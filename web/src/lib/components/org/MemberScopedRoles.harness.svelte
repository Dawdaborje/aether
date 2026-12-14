<!-- Test only: gives the component the query client it needs. -->
<script lang="ts">
	import { QueryClient, QueryClientProvider } from '@tanstack/svelte-query';
	import type { ComponentProps } from 'svelte';
	import MemberScopedRoles from './MemberScopedRoles.svelte';

	let props: ComponentProps<typeof MemberScopedRoles> = $props();
</script>

<QueryClientProvider client={new QueryClient()}>
	<MemberScopedRoles {...props} />
</QueryClientProvider>

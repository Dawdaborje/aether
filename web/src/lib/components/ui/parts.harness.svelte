<script lang="ts">
	import { Button } from './button';
	import { Input } from './input';
	import { Select } from './select';
	import { Badge } from './badge';
	import * as Card from './card';
	import * as Table from './table';
	import * as Tabs from './tabs';
	import * as Dialog from './dialog';
	import * as Popover from './popover';
</script>

<Button variant="outline" size="sm">Save</Button>
<Input />
<Select options={[{ value: 'a', label: 'A' }]} />
<Badge variant="secondary">New</Badge>
<Card.Root><Card.Header><Card.Title>Title</Card.Title></Card.Header></Card.Root>
<Tabs.Root value="a">
	<Tabs.List><Tabs.Trigger value="a">A</Tabs.Trigger></Tabs.List>
	<Tabs.Content value="a">A</Tabs.Content>
</Tabs.Root>
<Table.Root>
	<Table.Body><Table.Row><Table.Cell>x</Table.Cell></Table.Row></Table.Body>
</Table.Root>
<Dialog.Root open>
	<Dialog.Content><Dialog.Title>Dialog</Dialog.Title></Dialog.Content>
</Dialog.Root>
<Popover.Root>
	<Popover.Trigger>
		{#snippet child({ props })}<Button {...props} data-testid="trigger-button">Filter</Button
			>{/snippet}
	</Popover.Trigger>
</Popover.Root>
<Button data-part="page.button">Page</Button>

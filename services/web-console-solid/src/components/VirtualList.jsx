// Render only the visible rows of a long list.
// Props: {items, rowHeight, height, renderRow(item, index)}. Filled by package O09.
export default function VirtualList(props) {
  return <div>{props.items.length} rows</div>;
}

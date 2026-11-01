// Ask for a written reason before a destructive action.
// Props: {open, title, actionLabel, danger?, onConfirm(reason), onClose}. Filled by package O02.
export default function ReasonDialog(props) {
  return <div class="muted">{props.title}</div>;
}

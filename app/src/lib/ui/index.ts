// Public entry of the design system. Import the stylesheets once at the app root:
//   import "$lib/ui/tokens.css";
//   import "$lib/ui/base.css";
// The audio widgets (knobs, faders, meters) live in ./audio and are imported from there.

export { default as Icon } from "./icons/Icon.svelte";
export { ICON_NAMES, type IconName } from "./icons/shapes";

export { hueStyle, HUES, type Hue } from "./hue";
export * from "./theme.svelte";
export {
  press,
  hoverLift,
  staggerIn,
  fade,
  flyIn,
  popIn,
  slideIn,
  expandSlide,
  tokenMs,
  tokenEasing,
  motionReduced,
} from "./motion";

export { portal, layer, layerRoot, type LayerKind, type DismissReason } from "./layer/layers";
export { floating, type FloatingOptions, type Anchor } from "./layer/floating";
export { focusTrap, focusableIn } from "./layer/focus";
export type { Placement, Point } from "./layer/position";

export { default as Button } from "./primitives/Button.svelte";
export { default as IconButton } from "./primitives/IconButton.svelte";
export { default as Toggle } from "./primitives/Toggle.svelte";
export { default as Checkbox } from "./primitives/Checkbox.svelte";
export { default as RadioGroup, type RadioOption } from "./primitives/RadioGroup.svelte";
export { default as SegmentedControl, type SegmentOption } from "./primitives/SegmentedControl.svelte";
export { default as Tabs, type TabItem } from "./primitives/Tabs.svelte";
export { default as Slider } from "./primitives/Slider.svelte";
export { default as NumberField } from "./primitives/NumberField.svelte";
export { default as TextField } from "./primitives/TextField.svelte";
export { default as SearchField } from "./primitives/SearchField.svelte";
export { default as Select, type SelectOption } from "./primitives/Select.svelte";
export { default as ItemPicker, type ItemPickerOption } from "./primitives/ItemPicker.svelte";
export { default as Menu } from "./primitives/Menu.svelte";
export { default as ContextMenu } from "./primitives/ContextMenu.svelte";
export type { MenuItem } from "./primitives/menu-types";
export { default as Popover } from "./primitives/Popover.svelte";
export { default as Tooltip } from "./primitives/Tooltip.svelte";
export { tooltip, type TooltipOptions } from "./primitives/tooltip-state.svelte";
export { default as Modal } from "./primitives/Modal.svelte";
export { default as Drawer } from "./primitives/Drawer.svelte";
export { confirmDialog, type ConfirmOptions } from "./primitives/confirm.svelte";
export { toast, type ToastOptions, type ToastVariant } from "./toast/toast.svelte";
export { default as Panel } from "./primitives/Panel.svelte";
export { default as ModulePanel } from "./primitives/ModulePanel.svelte";
export { default as Callout } from "./primitives/Callout.svelte";
export { default as InfoPopover } from "./primitives/InfoPopover.svelte";
export { default as Badge } from "./primitives/Badge.svelte";
export { default as Chip } from "./primitives/Chip.svelte";
export { default as ProgressBar } from "./primitives/ProgressBar.svelte";
export { default as Spinner } from "./primitives/Spinner.svelte";
export { default as Skeleton } from "./primitives/Skeleton.svelte";
export { default as Divider } from "./primitives/Divider.svelte";
export { default as EmptyState } from "./primitives/EmptyState.svelte";
export { default as Kbd } from "./primitives/Kbd.svelte";
export { default as Collapsible } from "./primitives/Collapsible.svelte";
export { default as Accordion, type AccordionItem } from "./primitives/Accordion.svelte";
export { default as ScrollArea } from "./primitives/ScrollArea.svelte";
export { default as SidebarItem } from "./primitives/SidebarItem.svelte";
export { default as ColorSwatchPicker, type Swatch } from "./primitives/ColorSwatchPicker.svelte";
export { default as CardTile } from "./primitives/CardTile.svelte";
export { default as CatalogCard } from "./primitives/CatalogCard.svelte";
export { default as CardGrid, type CardGridItem } from "./primitives/CardGrid.svelte";
export { default as IconPicker, type IconChoice } from "./primitives/IconPicker.svelte";
export { default as ShortcutRow } from "./primitives/ShortcutRow.svelte";
export {
  acceleratorFromKeyEvent,
  interpretCaptureKey,
  liveModifiersFromEvent,
  splitShortcutTokens,
  type CaptureOutcome,
} from "./primitives/shortcut-capture";
export { default as ThemePreviewCard } from "./primitives/ThemePreviewCard.svelte";

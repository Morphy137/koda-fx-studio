// Open state of the Add filter panel, shared by the header button, the empty state and the
// actions that close it after a choice.
class AddFilterPanel {
  open = $state(false);
}

export const addFilterPanel = new AddFilterPanel();

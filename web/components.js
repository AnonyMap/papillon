// What Designer knows about interface components: palette, settings, and which settings hold other components.
const T = 'text', E = 'expr', B = 'bool', N = 'num', C = 'color', I = 'icon';
const list = (item, code) => ({ item, code });
const POS = ['ABOVE', 'ADJACENT', 'COLLAPSED', 'JUSTIFIED'], PAD = ['NONE', 'EVEN_LESS', 'LESS', 'STANDARD', 'MORE', 'EVEN_MORE'], MARGIN = ['NONE', 'EVEN_LESS', 'LESS', 'STANDARD', 'MORE', 'EVEN_MORE'], WIDTH = ['AUTO', 'EXTRA_NARROW', 'NARROW', 'NARROW_PLUS', 'MEDIUM', 'MEDIUM_PLUS', 'WIDE', 'WIDE_PLUS', 'EXTRA_WIDE', ...Array.from({ length: 10 }, (_, i) => (i + 1) + 'X')], SIZE = ['SMALL', 'STANDARD', 'MEDIUM', 'MEDIUM_PLUS', 'LARGE', 'LARGE_PLUS', 'EXTRA_LARGE'], SHAPE = ['SQUARED', 'SEMI_ROUNDED', 'ROUNDED'];
const BTN = 'a!buttonWidget(label: "Button", style: "OUTLINE")', STEP = 'a!wizardStep(label: "Step", contents: {})', SERIES = 'a!chartSeries(label: "Series", data: {3, 5, 2})', COL = 'a!gridColumn(label: "Column", value: null)';
const CARD_TEMPLATE = { id: E, primaryText: T, secondaryText: T, icon: I, iconColor: C, iconAltText: T, tooltip: T };
const FILE_BUTTON = { buttonStyle: ['OUTLINE', 'GHOST', 'LINK', 'SOLID'], buttonSize: ['SMALL', 'STANDARD', 'LARGE'], buttonColor: C };
const CHOICE_STYLE = { choicePosition: ['START', 'END'], choiceStyle: ['STANDARD', 'CARDS'] };
const STACK = ['NONE', 'NORMAL', 'PERCENT_TO_TOTAL'], CONFIG = { primaryGrouping: E, secondaryGrouping: E, measures: E, showIntervalsWithNoData: B };
const DISP = { accessibilityText: T, label: T, instructions: T, labelPosition: POS, helpTooltip: T }, IN = { ...DISP, value: E, saveInto: E, required: B, requiredMessage: T, readOnly: B, disabled: B, validations: E, validationGroup: T }, CHO = { data: E, choiceLabel: E, choiceValue: E, choiceLabels: E, choiceValues: E, searchDisplay: ['AUTO', 'ON', 'OFF'] }, CHART = { ...DISP, allowLegendFiltering: B, allowImageDownload: B, colorScheme: E, data: E, config: E, categories: E, series: list('chartSeries', SERIES), xAxisTitle: T, yAxisTitle: T, xAxisStyle: ['STANDARD', 'NONE'], yAxisStyle: ['STANDARD', 'MINIMAL', 'NONE'], allowDecimalAxisLabels: B, showLegend: B, showDataLabels: B, height: ['SHORT', 'MEDIUM', 'TALL'] },
  FOLDERS = { ...DISP, rootFolder: E, navigationValue: E, navigationSaveInto: E, selectionValue: E, selectionSaveInto: E, readOnly: B, height: ['SHORT', 'MEDIUM', 'TALL'] },
  MEMBERS = { ...DISP, rootGroup: E, pathValue: E, pathSaveInto: E, selectionValue: E, selectionSaveInto: E, readOnly: B, height: ['SHORT', 'MEDIUM', 'TALL'] };
const CONFIRM = { confirmHeader: T, confirmMessage: T, confirmButtonLabel: T, confirmButtonStyle: ['PRIMARY', 'DESTRUCTIVE'], cancelButtonLabel: T }, WEIGHTS = ['LIGHT', 'REGULAR', 'SEMI_BOLD', 'BOLD'], THICKNESS = ['THIN', 'MEDIUM', 'THICK'];
const VERTICAL = ['TOP', 'MIDDLE', 'BOTTOM'], OVERLAY = { style: ['DARK', 'SEMI_DARK', 'NONE', 'SEMI_LIGHT', 'LIGHT'], padding: PAD };
const SIDEBAR = { title: T, secondaryText: T, titleColor: C, secondaryTextColor: C, backgroundColor: C, image: E, imageSize: ['SMALL', 'MEDIUM', 'LARGE'], width: ['NARROW_PLUS', 'MEDIUM', 'MEDIUM_PLUS'], additionalContents: E };
const HISTORY = { ...DISP, recordType: E, identifier: E, recordIdentifier: E, eventData: E, operations: E, actors: E, changedFields: E, pagingInfo: E,
  emptyListMessage: T, refreshInterval: N, eventStyle: ['PREVIEW_LIST', 'FULL_LIST', 'TIMELINE'], formatTimestamp: ['DATE', 'DATE_TIME', 'DATE_TIME_TIMEZONE'],
  displayUser: ['NONE', 'INITIALS'], displayUserColorScheme: E, previewListPageSize: N, pageSize: N, showSearchBox: B, showReverseSortButton: B, collapseDetailsByDefault: B };
export const PARAMS = {
  sidebarTemplate: SIDEBAR, headerTemplateSidebar: SIDEBAR, headerTemplateSimple: { title: T, secondaryText: T },
  richTextNumberedList: { items: E }, richTextBulletedList: { items: E }, richTextListItem: { text: E, nestedList: E },
  paneLayout: { showPaneDividers: B, panes: list('pane', 'a!pane(contents: {})'), focusOnFirstInput: B },
  pane: { width: WIDTH.slice(0, 8), padding: PAD, backgroundColor: C, accessibilityText: T, focusOnFirstInput: B },
  headerContentLayout: { focusOnFirstInput: B, backgroundColor: C, contentsPadding: PAD, contentsWidth: ['FULL', 'EXTRA_NARROW', 'NARROW', 'MEDIUM', 'WIDE', 'EXTRA_WIDE'], header: E, footer: E, isHeaderFixed: B },
  headerTemplateImage: { title: T, secondaryText: T, titleColor: C, secondaryTextColor: C, backgroundColor: C, image: E, imageSize: ['SMALL', 'MEDIUM', 'LARGE'] },
  webContentField: { ...DISP, source: T, showBorder: B, height: ['SHORT', 'MEDIUM', 'TALL'], altText: T, disabled: B },
  newsEntryLink: { label: T, entry: E },
  headerTemplateFull: { title: T, secondaryText: T, titleColor: C, secondaryTextColor: C, backgroundColor: C, stampIcon: I, stampColor: C },
  formLayout: { focusOnFirstInput: B, titleBar: E, label: T, instructions: T, validations: E, buttons: E, skipAutoFocus: B, isTitleBarFixed: B, showTitleBarDivider: B, isButtonFooterFixed: B, showButtonDivider: B },
  wizardLayout: { focusOnFirstInput: B, titleBar: E, steps: list('wizardStep', STEP), style: ['DOT_VERTICAL', 'DOT_HORIZONTAL', 'CHEVRON_VERTICAL', 'CHEVRON_HORIZONTAL', 'LINE_VERTICAL', 'LINE_HORIZONTAL', 'MINIMAL'], showStepHeadings: B, isTitleBarFixed: B, showTitleBarDivider: B, isButtonFooterFixed: B, showButtonDivider: B }, wizardStep: { label: T, disableNextButton: B },
  sectionLayout: { label: T, labelIcon: I, labelSize: SIZE, labelColor: C, labelFontWeight: WEIGHTS, iconAltText: T, isCollapsible: B, isInitiallyCollapsed: B, divider: ['NONE', 'ABOVE', 'BELOW'], dividerColor: C, dividerWeight: THICKNESS, validations: E, marginBelow: MARGIN },
  columnsLayout: { stackWhen: E, columns: list('columnLayout', 'a!columnLayout(contents: {})'), alignVertical: ['TOP', 'MIDDLE', 'BOTTOM'], spacing: ['STANDARD', 'NONE', 'DENSE', 'SPARSE'], showDividers: B, marginBelow: MARGIN }, columnLayout: { width: WIDTH },
  cardLayout: { accessibilityText: T, tooltip: T, borderColor: C, link: E, style: C, height: ['AUTO', 'EXTRA_SHORT', 'SHORT', 'SHORT_PLUS', 'MEDIUM', 'MEDIUM_PLUS', 'TALL', 'TALL_PLUS', 'EXTRA_TALL'], padding: PAD, shape: SHAPE, showBorder: B, borderWeight: THICKNESS, showShadow: B, decorativeBarPosition: ['NONE', 'TOP', 'BOTTOM', 'START', 'END'], decorativeBarColor: C, marginBelow: MARGIN },
  cardGroupLayout: { cards: list('cardLayout', 'a!cardLayout(contents: {})'), cardWidth: ['NARROW', 'MEDIUM', 'WIDE'], spacing: ['STANDARD', 'NONE', 'DENSE', 'SPARSE'] },
  boxLayout: { label: T, labelFontWeight: WEIGHTS, borderWeight: THICKNESS, style: C, isCollapsible: B, isInitiallyCollapsed: B, padding: PAD, shape: SHAPE, marginBelow: MARGIN },
  sideBySideLayout: { stackWhen: E, items: list('sideBySideItem', 'a!sideBySideItem(item: a!richTextDisplayField(value: "Text"))'), alignVertical: ['TOP', 'MIDDLE', 'BOTTOM'], spacing: ['STANDARD', 'NONE', 'DENSE', 'SPARSE'] }, sideBySideItem: { width: ['AUTO', 'MINIMIZE', ...WIDTH.slice(-10)] },
  tabLayout: { selectedTab: E, selectedTabSaveInto: E, tabs: list('tabItem', 'a!tabItem(label: "Tab", contents: {})') }, tabItem: { id: E, label: T, icon: I },
  billboardLayout: { accessibilityText: T, backgroundColor: C, backgroundMedia: E, backgroundMediaPositionHorizontal: ['LEFT', 'CENTER', 'RIGHT'], backgroundMediaPositionVertical: VERTICAL, height: ['AUTO', 'EXTRA_SHORT', 'SHORT', 'SHORT_PLUS', 'MEDIUM', 'MEDIUM_PLUS', 'TALL', 'TALL_PLUS', 'EXTRA_TALL'], overlay: E },
  fullOverlay: { alignVertical: VERTICAL, ...OVERLAY }, barOverlay: { position: VERTICAL, ...OVERLAY },
  columnOverlay: { position: ['START', 'CENTER', 'END'], width: ['NARROW', 'MEDIUM', 'WIDE'], alignVertical: VERTICAL, ...OVERLAY },
  encryptedTextField: { ...IN, placeholder: T, characterLimit: N },
  textField: { ...IN, placeholder: T, characterLimit: N, showCharacterCount: B, masked: B, inputPurpose: ['NAME', 'EMAIL', 'PHONE_NUMBER', 'STREET_ADDRESS', 'POSTAL_CODE', 'OFF'] }, paragraphField: { ...IN, placeholder: T, height: ['SHORT', 'MEDIUM', 'TALL'], characterLimit: N, showCharacterCount: B }, styledTextEditorField: { ...IN, placeholder: T, height: ['EXTRA_SHORT', 'SHORT', 'SHORT_PLUS', 'MEDIUM', 'MEDIUM_PLUS', 'TALL', 'TALL_PLUS', 'EXTRA_TALL'], sizeLimit: N, allowedFormats: E }, integerField: { ...IN, placeholder: T }, floatingPointField: { ...IN, placeholder: T }, dateField: { ...IN, align: ['LEFT', 'CENTER', 'RIGHT'] }, dateTimeField: IN, timeDisplayField: { ...DISP, value: E },
  toggleField: { ...IN, ...CHOICE_STYLE, choiceLabel: T }, dropdownField: { ...IN, ...CHO, sort: E, placeholder: T }, multipleDropdownField: { ...IN, ...CHO, sort: E, placeholder: T }, radioButtonField: { ...IN, ...CHO, ...CHOICE_STYLE, choiceLayout: ['STACKED', 'COMPACT'] }, checkboxField: { ...IN, ...CHO, ...CHOICE_STYLE, choiceLayout: ['STACKED', 'COMPACT'] }, cardChoiceField: { ...IN, data: E, sort: E, cardTemplate: E, maxSelections: N, align: ['START', 'CENTER', 'END'], showShadow: B, spacing: ['STANDARD', 'MORE', 'EVEN_MORE'] },
  cardTemplateTile: CARD_TEMPLATE, cardTemplateBarTextJustified: CARD_TEMPLATE, cardTemplateBarTextStacked: CARD_TEMPLATE,
  pickerFieldCustom: { ...IN, selectedLabels: E, selectedLinks: E, selectedTooltips: E, suggestFunction: E, placeholder: T, maxSelections: N },
  pickerFieldDocuments: { ...IN, placeholder: T, maxSelections: N, folderFilter: E },
  pickerFieldFolders: { ...IN, placeholder: T, maxSelections: N, folderFilter: E },
  pickerFieldDocumentsAndFolders: { ...IN, placeholder: T, maxSelections: N, folderFilter: E },
  pickerFieldUsersAndGroups: { ...IN, placeholder: T, maxSelections: N, groupFilter: E },
  pickerFieldUsers: { ...IN, placeholder: T, maxSelections: N, groupFilter: E }, pickerFieldGroups: { ...IN, placeholder: T, maxSelections: N, groupFilter: E }, pickerFieldRecords: { ...IN, showRecordLinks: B, recordType: E, placeholder: T, maxSelections: N, filters: E }, fileUploadField: { ...IN, ...FILE_BUTTON, target: E, fileNames: E, fileDescriptions: E, documentActions: E, maxSelections: N, placeholder: T, buttonDisplay: ['LABEL', 'ICON', 'LABEL_AND_ICON'] }, signatureField: { ...IN, ...FILE_BUTTON, target: E, fileName: E, fileDescription: E },
  videoField: { ...DISP, videos: E, size: ['SMALL', 'MEDIUM', 'LARGE', 'FIT'], align: ['START', 'CENTER', 'END'] },
  webVideo: { source: T, altText: T, caption: T },
  documentDownloadLink: { label: T, document: E },
  documentViewerField: { ...DISP, document: E, disabled: B, altText: T, initialPageDisplay: N, highlightedText: T, height: ['SHORT', 'MEDIUM', 'TALL', 'EXTRA_TALL'] },
  submitLink: { label: T, value: E, saveInto: E, skipValidation: B, validationGroup: T, ...CONFIRM },
  eventHistoryList: HISTORY,
  eventHistoryListField: HISTORY,
  recordActionItem: { action: E, identifier: E },
  iconIndicator: { icon: T }, iconNewsEvent: { icon: T, color: ['BLUE', 'ORANGE', 'GREEN', 'PURPLE', 'GREY', 'RED'] },
  richTextImage: { image: E, size: SIZE, altText: T, caption: T, link: E },
  userImage: { user: E, altText: T, caption: T, link: E, backgroundColor: C },
  documentImage: { document: E, altText: T, caption: T, link: E }, webImage: { source: T, altText: T, caption: T, link: E },
  richTextDisplayField: { ...DISP, value: E, preventWrapping: B, align: ['LEFT', 'CENTER', 'RIGHT'] }, richTextItem: { text: T, highlightColor: C, size: SIZE, color: C, style: ['PLAIN', 'STRONG', 'EMPHASIS', 'UNDERLINE', 'STRIKETHROUGH'], link: E }, richTextIcon: { icon: I, link: E, linkStyle: ['STANDALONE', 'INLINE'], altText: T, caption: T, size: SIZE, color: C }, richTextHeader: { text: T, size: ['SMALL', 'MEDIUM', 'LARGE'] },
  headingField: { text: T, size: ['EXTRA_SMALL', 'SMALL', 'MEDIUM', 'MEDIUM_PLUS', 'LARGE', 'LARGE_PLUS', 'EXTRA_LARGE'], color: C, align: ['START', 'CENTER', 'END'] }, linkField: { ...DISP, links: E }, tagField: { ...DISP, tags: list('tagItem', 'a!tagItem(text: "Tag")'), align: ['START', 'CENTER', 'END'], size: ['SMALL', 'STANDARD', 'LARGE'] }, tagItem: { text: T, backgroundColor: C, textColor: C, tooltip: T, link: E, icon: I, iconPosition: ['START', 'END'], showBorder: B, borderColor: C },
  progressBarField: { ...DISP, percentage: E, color: C, showPercentage: B, style: ['THIN', 'THICK'] },
  gaugeFraction: { denominator: E }, gaugeIcon: { icon: I, altText: T, color: C },
  gaugeField: { ...DISP, percentage: E, primaryText: E, secondaryText: T, size: ['SMALL', 'MEDIUM', 'LARGE'], align: ['START', 'CENTER', 'END'], tooltip: T, color: C }, kpiField: { ...DISP, data: E, primaryMeasure: E, secondaryMeasure: E, primaryText: T, secondaryText: T,
    icon: I, iconStyle: ['ICON', 'STAMP'], iconColor: C, primaryTextColor: C, primaryMeasureColor: C, secondaryTextColor: C,
    primaryTextStyle: ['PLAIN', 'EMPHASIS', 'STRONG'], align: ['START', 'CENTER', 'END'], size: ['SMALL', 'STANDARD', 'LARGE'],
    template: ['COMPACT', 'ADJACENT', 'STACKED'], trend: ['AUTO', 'DIFFERENCE', 'PERCENTAGE', 'NONE'], trendColor: E, trendIcon: E, trendFormat: E, tooltip: T }, stampField: { ...DISP, tooltip: T, icon: I, text: T, backgroundColor: C, contentColor: C, borderColor: C, link: E, align: ['START', 'CENTER', 'END'], shape: ['CIRCLE', ...SHAPE], size: ['EXTRA_TINY', 'TINY', 'EXTRA_SMALL', 'SMALL', 'MEDIUM', 'LARGE', 'EXTRA_LARGE'] }, milestoneField: { ...DISP, orientation: ['HORIZONTAL', 'VERTICAL'], stepStyle: ['LINE', 'CHEVRON', 'DOT'], steps: E, active: E, links: E, color: C },
  messageBanner: { primaryText: T, secondaryText: T, backgroundColor: ['INFO', 'SUCCESS', 'WARN', 'ERROR'], icon: I, highlightColor: C }, imageField: { ...DISP, images: E, isThumbnail: B, isGallery: B, showCaption: B, style: ['STANDARD', 'AVATAR', 'GALLERY'], size: ['ICON', 'ICON_PLUS', 'TINY', 'EXTRA_SMALL', 'SMALL', 'SMALL_PLUS', 'MEDIUM', 'MEDIUM_PLUS', 'LARGE', 'LARGE_PLUS', 'EXTRA_LARGE', 'FIT', 'GALLERY'], align: ['START', 'CENTER', 'END'] }, horizontalLine: { color: C, weight: ['THIN', 'MEDIUM', 'THICK'], style: ['SOLID', 'DOT', 'DASH'], marginBelow: MARGIN },
  gridLayout: { ...DISP, allowRowReordering: B, rowOrderTooltip: B, rowOrderData: E, rowOrderField: E, headerCells: E, rows: E, rowHeader: N, shadeAlternateRows: B, selectable: B, selectionValue: E, selectionSaveInto: E, selectionRequired: B, selectionDisabled: B },
  gridRowLayout: { id: E, contents: E, selectionDisabled: B },
  gridField: { label: T, instructions: T, data: E, columns: list('gridColumn', COL), pageSize: N, initialSorts: E, secondarySorts: E, emptyGridMessage: T, showSearchBox: B, smartSearchType: ['LEXICAL', 'SEMANTIC'], similarityScoreThreshold: N, searchFields: E, selectionRequired: B, selectionRequiredMessage: T, openActionsIn: ['DIALOG', 'SAME_TAB', 'NEW_TAB'], showRefreshButton: B, showExportButton: B, userFilters: E, showManageFiltersMenu: B, recordActions: E, selectable: B, disableRowSelectionWhen: E, showSelectionCount: B, selectionStyle: ['CHECKBOX', 'ROW_HIGHLIGHT'], selectionValue: E, selectionSaveInto: E, spacing: ['STANDARD', 'DENSE'], height: ['AUTO', 'SHORT', 'MEDIUM', 'TALL'], borderStyle: ['STANDARD', 'LIGHT'], refreshAfter: E },
  gridColumn: { label: T, exportWhen: B, value: E, sortField: E, align: ['START', 'CENTER', 'END'], width: ['AUTO', 'ICON', 'NARROW', 'NARROW_PLUS', 'MEDIUM', 'WIDE', '1X', '2X', '3X'], backgroundColor: C, helpTooltip: T },
  chartReferenceLine: { label: T, value: E, color: C, style: ['DASH', 'SOLID', 'DOT', 'DASHDOT', 'SHORTDASH'], showWhen: B },
  scatterChartField: { ...DISP, data: E, xAxisMin: N, xAxisMax: N, yAxisMin: N, yAxisMax: N, referenceLines: list('chartReferenceLine', 'a!chartReferenceLine(label: "Target", value: 0)'), primaryGrouping: E, secondaryGrouping: E, xAxisMeasure: E, yAxisMeasure: E, xAxisTitle: T, yAxisTitle: T, showLegend: B, showDataLabels: B },
  orgChartField: { ...DISP, value: E, saveInto: E, showAllAncestors: B, showTotalCounts: B },
  hierarchyBrowserFieldTree: { ...DISP, nodeConfigs: E, pathValue: E, pathSaveInto: E, nextLevelValues: E },
  hierarchyBrowserFieldColumns: { ...DISP, firstColumnValues: E, nodeConfigs: E, pathValue: E, pathSaveInto: E, nextColumnValues: E, selectionValue: E, selectionSaveInto: E },
  documentBrowserFieldColumns: FOLDERS, folderBrowserFieldColumns: FOLDERS, documentAndFolderBrowserFieldColumns: FOLDERS,
  userBrowserFieldColumns: MEMBERS, groupBrowserFieldColumns: { ...MEMBERS, hideUsers: B }, userAndGroupBrowserFieldColumns: MEMBERS,
  columnChartField: { ...CHART, stacking: STACK }, barChartField: { ...CHART, stacking: STACK }, lineChartField: { ...CHART, connectNulls: B }, areaChartField: { ...CHART, stacking: STACK, connectNulls: B },
  columnChartConfig: CONFIG, barChartConfig: CONFIG, lineChartConfig: CONFIG, areaChartConfig: CONFIG,
  pieChartField: { ...DISP, allowLegendFiltering: B, allowImageDownload: B, seriesLabelStyle: ['ON_CHART', 'LEGEND', 'NONE'], style: ['PIE', 'DONUT'], showAsPercentage: B, showTooltips: B, colorScheme: E, data: E, config: E, series: list('chartSeries', 'a!chartSeries(label: "Slice", data: 1)'), showDataLabels: B, height: ['SHORT', 'MEDIUM', 'TALL'] }, chartSeries: { label: T, data: E, color: C, links: E },
  buttonArrayLayout: { buttons: list('buttonWidget', BTN), align: ['START', 'CENTER', 'END'], marginBelow: MARGIN }, buttonLayout: { primaryButtons: list('buttonWidget', BTN.replace('OUTLINE', 'SOLID')), secondaryButtons: list('buttonWidget', BTN) },
  buttonWidget: { label: T, icon: I, value: E, saveInto: E, submit: B, loadingIndicator: B, validate: B, validationGroup: T, disabled: B, iconPosition: ['START', 'END'], ...CONFIRM, style: ['SOLID', 'OUTLINE', 'GHOST', 'LINK'], color: C, size: ['SMALL', 'STANDARD', 'LARGE'], width: ['MINIMIZE', 'FILL'], tooltip: T },
  portalPageLink: { label: T, page: T, parameters: E },
  dynamicLink: { label: T, value: E, saveInto: E }, recordLink: { targetLocation: E, label: T, recordType: E, identifier: E }, safeLink: { label: T, uri: E, openLinkIn: ['NEW_TAB', 'SAME_TAB'] }, startProcessLink: { label: T, processModel: E, processParameters: E, bannerMessage: T }, userRecordLink: { label: T, user: E, openLinkIn: ['SAME_TAB', 'NEW_TAB'] }, recordActionField: { actions: E, openActionsIn: ['DIALOG', 'SAME_TAB', 'NEW_TAB'], accessibilityText: T, display: ['LABEL_AND_ICON', 'LABEL', 'ICON'], style: ['TOOLBAR', 'LINKS', 'CARDS', 'MENU', 'MENU_ICON', 'SIDEBAR', 'CALL_TO_ACTION', 'TOOLBAR_PRIMARY', 'SIDEBAR_PRIMARY'], align: ['START', 'CENTER', 'END'] }, validationMessage: { message: T, validateAfter: ['REFRESH', 'SUBMIT'] },
};
for (const [name, params] of Object.entries(PARAMS)) {
  if (/(Field$|Layout$|^pickerField)/.test(name) && !['columnLayout', 'formLayout', 'headerContentLayout'].includes(name)) {
    params.marginAbove = MARGIN;
    params.marginBelow = MARGIN;
  }
}
/** Where a component's settings appear. Anything not named is under Behavior. */
const GROUPS = {
  Content: 'label instructions text columns steps tabs items cards buttons primaryButtons secondaryButtons links tags images titleBar primaryText secondaryText helpTooltip placeholder choiceLabels choiceValues icon labelIcon altText caption message xAxisTitle yAxisTitle emptyGridMessage tooltip contents item cardTemplate'.split(' '),
  Data: 'fileNames fileName fileDescriptions fileDescription sort data choiceLabel choiceValue value saveInto series categories config recordType identifier percentage primaryMeasure secondaryMeasure selectedTab selectedTabSaveInto rowOrderData rowOrderField searchFields measures primaryGrouping secondaryGrouping active uri filters groupFilter target processModel processParameters initialSorts secondarySorts selectionValue selectionSaveInto sortField userFilters recordActions actions pageSize'.split(' '),
  Styling: 'buttonStyle buttonDisplay buttonSize buttonColor orientation stepStyle labelPosition labelSize labelColor style color size width height padding shape align alignVertical spacing showBorder showShadow showDividers divider decorativeBarPosition decorativeBarColor backgroundColor textColor contentColor backgroundMedia highlightColor borderColor contentsPadding marginAbove marginBelow weight borderStyle shadeAlternateRows showLegend showDataLabels showPercentage choiceLayout choiceStyle choicePosition cardWidth selectionStyle xAxisStyle yAxisStyle seriesLabelStyle iconColor iconStyle primaryTextStyle primaryTextColor secondaryTextColor primaryMeasureColor template trendColor trendIcon trendFormat'.split(' '),
};
export const GROUP_NAMES = ['Content', 'Data', 'Behavior', 'Styling'];
export const groupOf = p => Object.keys(GROUPS).find(g => GROUPS[g].includes(p)) || 'Behavior';
/** The argument that holds what is inside a container. */
export const INSIDE = { sectionLayout: 'contents', cardLayout: 'contents', boxLayout: 'contents', columnLayout: 'contents', formLayout: 'contents', tabItem: 'contents', headerContentLayout: 'contents', pane: 'contents', wizardStep: 'contents', fullOverlay: 'contents', barOverlay: 'contents', columnOverlay: 'contents', buttonArrayLayout: 'buttons', sideBySideItem: 'item' };
/** Containers whose children sit side by side. */
export const ACROSS = new Set(['columnsLayout', 'sideBySideLayout', 'buttonArrayLayout', 'buttonLayout', 'cardGroupLayout']);
const NAMES = { value: 'Display value', saveInto: 'Save input to', showWhen: 'Visibility', readOnly: 'Read-only', marginBelow: 'Margin below', sortField: 'Sort by', userFilters: 'User filters', pageSize: 'Rows per page', contents: 'Contents' };
export const human = p => NAMES[p] || p.replace(/([a-z])([A-Z])/g, '$1 $2').toLowerCase().replace(/^./, c => c.toUpperCase());
const LABELS = { documentBrowserFieldColumns: 'Document browser', folderBrowserFieldColumns: 'Folder browser', documentAndFolderBrowserFieldColumns: 'Document and folder browser', userBrowserFieldColumns: 'User browser', groupBrowserFieldColumns: 'Group browser', userAndGroupBrowserFieldColumns: 'User and group browser', tabLayout: 'Tabs', textField: 'Text', paragraphField: 'Paragraph', integerField: 'Integer', floatingPointField: 'Decimal', pickerFieldUsers: 'User picker', pickerFieldGroups: 'Group picker', pickerFieldRecords: 'Record picker', richTextDisplayField: 'Rich text', buttonArrayLayout: 'Buttons', buttonLayout: 'Form buttons', buttonWidget: 'Button', gridField: 'Read-only grid', fileUploadField: 'File upload', checkboxField: 'Checkboxes', radioButtonField: 'Radio buttons', styledTextEditorField: 'Styled text editor', kpiField: 'KPI', localVariables: 'Local variables' };
export const title = n => LABELS[n] || human(n.replace(/(Layout|Field|Widget)$/, ''));

const F = (t, x = '', label = title(t)) => `a!${t}(\n  label: "${label}",\n  value: null,\n  saveInto: {}${x}\n)`;
const CH = ',\n  choiceLabels: {"Option 1", "Option 2"},\n  choiceValues: {1, 2}';
const chart = (t, s = SERIES) => `a!${t}(\n  label: "${title(t)}",\n  categories: {"A", "B", "C"},\n  series: {\n    ${s}\n  }\n)`;
/** [component, icon, code]; code "grid" asks for a record type first. */
export const PALETTE = {
  Layouts: [['headerContentLayout', 'home', 'a!headerContentLayout(header: a!billboardLayout(overlay: a!barOverlay(contents: a!headingField(text: "Welcome"))), contents: {})'],
    ['billboardLayout', 'image', 'a!billboardLayout(overlay: a!columnOverlay(contents: {}))'], ['sectionLayout', 'section', 'a!sectionLayout(\n  label: "Section",\n  contents: {}\n)'], ['columnsLayout', 'columns', 'a!columnsLayout(\n  columns: {\n    a!columnLayout(contents: {}),\n    a!columnLayout(contents: {})\n  }\n)'], ['cardLayout', 'card', 'a!cardLayout(\n  contents: {}\n)'], ['cardGroupLayout', 'table', 'a!cardGroupLayout(\n  cards: {\n    a!cardLayout(contents: {}),\n    a!cardLayout(contents: {})\n  }\n)'], ['boxLayout', 'archive', 'a!boxLayout(\n  label: "Box",\n  contents: {}\n)'], ['sideBySideLayout', 'columns', 'a!sideBySideLayout(\n  items: {\n    a!sideBySideItem(item: a!richTextDisplayField(value: "Left")),\n    a!sideBySideItem(item: a!richTextDisplayField(value: "Right"))\n  }\n)'], ['tabLayout', 'folder', 'a!tabLayout(\n  tabs: {\n    a!tabItem(label: "First", contents: {}),\n    a!tabItem(label: "Second", contents: {})\n  }\n)'], ['formLayout', 'file', 'a!formLayout(\n  label: "Form",\n  contents: {},\n  buttons: a!buttonLayout(\n    primaryButtons: {\n      a!buttonWidget(label: "Submit", submit: true, style: "SOLID")\n    }\n  )\n)']],
  Inputs: [['textField', 'text', F('textField')], ['encryptedTextField', 'lock', F('encryptedTextField')], ['paragraphField', 'comment', F('paragraphField')], ['integerField', 'number', F('integerField')], ['floatingPointField', 'number', F('floatingPointField')], ['dateField', 'calendar', F('dateField')], ['dateTimeField', 'clock', F('dateTimeField')], ['styledTextEditorField', 'pencil', F('styledTextEditorField')], ['fileUploadField', 'upload', F('fileUploadField')], ['signatureField', 'pencil', F('signatureField')]],
  Selection: [['dropdownField', 'chevron-down', F('dropdownField', CH + ',\n  placeholder: "Choose"')], ['multipleDropdownField', 'list', F('multipleDropdownField', CH + ',\n  placeholder: "Choose"')], ['radioButtonField', 'radio', F('radioButtonField', CH)], ['checkboxField', 'checkbox', F('checkboxField', CH)], ['toggleField', 'toggle', F('toggleField')], ['cardChoiceField', 'check', F('cardChoiceField', ',\n  data: {"First", "Second"},\n  cardTemplate: a!cardTemplateTile(id: fv!data, primaryText: fv!data),\n  maxSelections: 1')]],
  Pickers: [['pickerFieldUsers', 'user', F('pickerFieldUsers', ',\n  maxSelections: 1')], ['pickerFieldGroups', 'users', F('pickerFieldGroups', ',\n  maxSelections: 1')]],
  Display: [['webContentField', 'globe', 'a!webContentField(label: "Web content", source: "")'], ['newsEntryLink', 'link', 'a!newsEntryLink(label: "Read post", entry: null)'], ['eventHistoryList', 'list', 'a!eventHistoryList(label: "History", recordType: null, identifier: null)'], ['videoField', 'play', 'a!videoField(label: "Video", videos: a!webVideo(source: ""))'], ['documentViewerField', 'file', 'a!documentViewerField(label: "Document", document: null)'], ['recordActionField', 'bolt', 'a!recordActionField(actions: a!recordActionItem(action: null))'], ['imageField', 'file', 'a!imageField(images: a!userImage(user: loggedInUser()), size: "TINY")'], ['richTextDisplayField', 'text', 'a!richTextDisplayField(\n  labelPosition: "COLLAPSED",\n  value: {\n    a!richTextItem(text: "Text", style: "STRONG")\n  }\n)'], ['headingField', 'flag', 'a!headingField(text: "Heading", size: "MEDIUM")'], ['linkField', 'link', 'a!linkField(\n  links: a!safeLink(label: "Link", uri: "https://example.com")\n)'], ['tagField', 'tag', 'a!tagField(\n  tags: {\n    a!tagItem(text: "Tag", backgroundColor: "#3D5A99")\n  }\n)'], ['stampField', 'star', 'a!stampField(icon: "star", backgroundColor: "#3D5A99")'], ['messageBanner', 'info', 'a!messageBanner(primaryText: "Message", backgroundColor: "INFO")'], ['timeDisplayField', 'clock', 'a!timeDisplayField(label: "Time", value: time(9, 30, 0))'], ['gaugeField', 'chart-pie', 'a!gaugeField(label: "Gauge", percentage: 60)'], ['progressBarField', 'minus', 'a!progressBarField(label: "Progress", percentage: 40)'], ['milestoneField', 'arrow-right', 'a!milestoneField(steps: {"First", "Second", "Third"}, active: 2)'], ['horizontalLine', 'minus', 'a!horizontalLine()']],
  'Browsers': [['documentBrowserFieldColumns', 'folder', 'a!documentBrowserFieldColumns(label: "Documents", rootFolder: null, height: "MEDIUM")'], ['folderBrowserFieldColumns', 'folder', 'a!folderBrowserFieldColumns(label: "Folders", rootFolder: null, height: "MEDIUM")'],
    ['documentAndFolderBrowserFieldColumns', 'folder', 'a!documentAndFolderBrowserFieldColumns(label: "Documents and folders", rootFolder: null, height: "MEDIUM")'], ['userBrowserFieldColumns', 'user', 'a!userBrowserFieldColumns(label: "People", rootGroup: null, height: "MEDIUM")'],
    ['groupBrowserFieldColumns', 'users', 'a!groupBrowserFieldColumns(label: "Groups", rootGroup: null, height: "MEDIUM")'], ['userAndGroupBrowserFieldColumns', 'users', 'a!userAndGroupBrowserFieldColumns(label: "People and groups", rootGroup: null, height: "MEDIUM")'],
    ['orgChartField', 'users', 'a!orgChartField(value: loggedInUser())'],
    ['hierarchyBrowserFieldTree', 'folder', 'a!hierarchyBrowserFieldTree(pathValue: {"Home"}, nextLevelValues: {"Work", "People"}, nodeConfigs: a!hierarchyBrowserFieldTreeNode(id: fv!nodeValue, label: fv!nodeValue))'],
    ['hierarchyBrowserFieldColumns', 'folder', 'a!hierarchyBrowserFieldColumns(firstColumnValues: {"Home"}, pathValue: {"Home"}, nextColumnValues: {"Work", "People"}, nodeConfigs: a!hierarchyBrowserFieldColumnsNode(id: fv!nodeValue, label: fv!nodeValue))']],
  'Grids and charts': [['scatterChartField', 'line-up', 'a!scatterChartField(label: "Scatter", data: {a!map(x: 1, y: 4), a!map(x: 3, y: 2)})'], ['gridField', 'table', 'grid'], ['columnChartField', 'bar-chart', chart('columnChartField')], ['barChartField', 'bar-chart', chart('barChartField')], ['lineChartField', 'line-up', chart('lineChartField')], ['pieChartField', 'pie', 'a!pieChartField(\n  label: "Pie chart",\n  series: {\n    a!chartSeries(label: "A", data: 3),\n    a!chartSeries(label: "B", data: 5)\n  }\n)']],
  Actions: [['buttonArrayLayout', 'play', 'a!buttonArrayLayout(\n  buttons: {\n    ' + BTN + '\n  }\n)'], ['buttonWidget', 'play', BTN]],
};
const card = (l, v, c) => `a!cardLayout(\n      contents: {\n        a!richTextDisplayField(labelPosition: "COLLAPSED", value: a!richTextItem(text: "${l}", color: "SECONDARY")),\n        a!richTextDisplayField(labelPosition: "COLLAPSED", value: a!richTextItem(text: "${v}", size: "LARGE", style: "STRONG"))\n      },\n      decorativeBarPosition: "START",\n      decorativeBarColor: "${c}"\n    )`;
/** Ready-made groups of components with placeholder content. */
export const PATTERNS = [
  ['Number cards', 'table', 'Three figures in a row', `a!cardGroupLayout(\n  cards: {\n    ${card('Open', '24', '#3D5A99')},\n    ${card('Waiting', '7', '#9A5B00')},\n    ${card('Done', '118', '#1B7F5C')}\n  }\n)`],
  ['Details in two columns', 'columns', 'Labels beside read-only values', 'a!sectionLayout(\n  label: "Details",\n  contents: {\n    a!columnsLayout(\n      columns: {\n        a!columnLayout(\n          contents: {\n            a!textField(label: "Name", labelPosition: "ADJACENT", value: "Value", readOnly: true),\n            a!textField(label: "Owner", labelPosition: "ADJACENT", value: "Value", readOnly: true)\n          }\n        ),\n        a!columnLayout(\n          contents: {\n            a!textField(label: "Status", labelPosition: "ADJACENT", value: "Value", readOnly: true),\n            a!textField(label: "Updated", labelPosition: "ADJACENT", value: "Value", readOnly: true)\n          }\n        )\n      }\n    )\n  }\n)'],
  ['Title with a button', 'play', 'A heading on the left, an action on the right', 'a!sideBySideLayout(\n  alignVertical: "MIDDLE",\n  items: {\n    a!sideBySideItem(item: a!headingField(text: "Title", size: "LARGE")),\n    a!sideBySideItem(\n      item: a!buttonArrayLayout(buttons: {a!buttonWidget(label: "New", style: "SOLID")}, align: "END"),\n      width: "MINIMIZE"\n    )\n  }\n)'],
  ['Empty state', 'info', 'What to show when there is nothing yet', 'a!cardLayout(\n  contents: {\n    a!richTextDisplayField(\n      labelPosition: "COLLAPSED",\n      align: "CENTER",\n      value: {\n        a!richTextItem(text: "Nothing here yet", size: "MEDIUM", style: "STRONG"),\n        char(10),\n        a!richTextItem(text: "Create the first one to get started.", color: "SECONDARY")\n      }\n    )\n  },\n  padding: "MORE"\n)'],
  ['Address', 'home', 'Street, city and postcode', 'a!sectionLayout(\n  label: "Address",\n  contents: {\n    a!textField(label: "Street", value: null, saveInto: {}),\n    a!columnsLayout(\n      columns: {\n        a!columnLayout(contents: {a!textField(label: "City", value: null, saveInto: {})}),\n        a!columnLayout(contents: {a!textField(label: "Postcode", value: null, saveInto: {})}, width: "NARROW")\n      }\n    )\n  }\n)'],
  ['Task Report', 'table', 'My open tasks, newest first', `a!localVariables(
  local!status: -1,
  local!start: 1,
  local!sort: a!sortInfo("c2", false),
  a!sectionLayout(
    label: "My Tasks",
    contents: {
      a!dropdownField(label: "Status", choiceLabels: {"All open", "Assigned", "Accepted"},
        choiceValues: {-1, 0, 1}, value: local!status,
        saveInto: {local!status, a!save(local!start, 1)}),
      a!gridField(
        label: "Tasks", pageSize: 10, initialSorts: local!sort,
        data: a!queryProcessAnalytics(
          report: "My Tasks",
          query: a!query(
            pagingInfo: a!pagingInfo(local!start, 10, local!sort),
            filter: a!queryFilter(field: "c5", operator: "=", value: local!status, applyWhen: local!status >= 0)
          )
        ),
        pagingSaveInto: {
          a!save(local!start, save!value.startIndex),
          a!save(local!sort, a!defaultValue(save!value.sort, local!sort))
        },
        columns: {
          a!gridColumn(label: "Name", sortField: "c0", value:
            a!linkField(links: a!processTaskLink(label: fv!row.c0, task: fv!row.dp0))),
          a!gridColumn(label: "Process", sortField: "c3", value: fv!row.c3),
          a!gridColumn(label: "Status", sortField: "c5", value: if(fv!row.c5 = 1, "Accepted", "Assigned")),
          a!gridColumn(label: "Assigned To", value: a!richTextDisplayField(value:
            a!forEach(items: fv!row.c8, expression: {if(fv!isFirst, "", ", "), a!match(
              value: a!doesGroupExist(fv!item),
              equals: true, then: group(fv!item, "groupName"),
              default: a!richTextItem(text: fv!item, link: a!userRecordLink(user: fv!item))
            )})
          )),
          a!gridColumn(label: "Received On", sortField: "c2", value: fv!row.c2)
        }
      )
    }
  )
)`],
];
const BUTTONS = '  buttons: a!buttonLayout(\n    primaryButtons: {\n      a!buttonWidget(label: "Submit", submit: true, style: "SOLID")\n    },\n    secondaryButtons: {\n      a!buttonWidget(label: "Cancel", value: true, saveInto: ri!cancel, submit: true, validate: false, style: "OUTLINE")\n    }\n  )\n)';
/** Starting points for an empty interface. Forms need a `cancel` input. */
export const TEMPLATES = [
  ['Simple form', 'file', 'One column, with Submit and Cancel', 'a!formLayout(\n  label: "Form",\n  contents: {\n    a!sectionLayout(\n      contents: {\n        a!textField(label: "Text", value: null, saveInto: {})\n      }\n    )\n  },\n' + BUTTONS, true],
  ['Two-column form', 'columns', 'For longer forms', 'a!formLayout(\n  label: "Form",\n  contents: {\n    a!sectionLayout(\n      label: "Section",\n      contents: {\n        a!columnsLayout(\n          columns: {\n            a!columnLayout(contents: {a!textField(label: "Text", value: null, saveInto: {})}),\n            a!columnLayout(contents: {a!dateField(label: "Date", value: null, saveInto: {})})\n          }\n        )\n      }\n    )\n  },\n' + BUTTONS, true],
  ['Wizard', 'arrow-right', 'A form in steps', 'a!wizardLayout(\n  steps: {\n    a!wizardStep(\n      label: "First step",\n      contents: {\n        a!textField(label: "Text", value: null, saveInto: {})\n      }\n    ),\n    a!wizardStep(label: "Review", contents: {})\n  },\n  primaryButtons: {\n    a!buttonWidget(label: "Submit", submit: true, style: "SOLID")\n  }\n)'],
  ['Page with sections', 'section', 'A heading and content below', '{\n  a!headingField(text: "Page title", size: "LARGE"),\n  a!sectionLayout(label: "Section", contents: {})\n}'],
  ['Main and side columns', 'columns', 'Wide content with details beside it', '{\n  a!columnsLayout(\n    columns: {\n      a!columnLayout(contents: {a!sectionLayout(label: "Main", contents: {})}),\n      a!columnLayout(contents: {a!cardLayout(contents: {})}, width: "MEDIUM")\n    }\n  )\n}'],
  ['Dashboard', 'bar-chart', 'Figures and charts', `{\n  ${PATTERNS[0][3].replace(/\n/g, '\n  ')},\n  a!columnsLayout(\n    columns: {\n      a!columnLayout(\n        contents: {\n          ${chart('columnChartField').replace(/\n/g, '\n          ')}\n        }\n      ),\n      a!columnLayout(\n        contents: {\n          ${chart('lineChartField').replace(/\n/g, '\n          ')}\n        }\n      )\n    }\n  )\n}`],
];

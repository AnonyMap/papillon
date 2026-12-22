// Short help for the functions designers use most: "group | inputs | what it does".
const T = `
numprocessesforprocessmodelforstatus|Process|processModelId, status, includeSubProcessData|Counts instances with a given status
numtasksforprocessmodelforstatus|Process|processModelId, status, includeSubProcessData|Counts tasks with a given status
numontimeprocessesforprocessmodel|Process|processModelId, includeSubProcessData|Counts processes within a fixed model deadline
numoverdueprocessesforprocessmodel|Process|processModelId, includeSubProcessData|Counts processes past a fixed model deadline, including late completions
averagetasklagtimeforprocessmodel|Process|Id, includeSubProcessData|Average days from assignment to the first recorded a!acceptTask
averagetaskworktimeforprocessmodel|Process|Id, includeSubProcessData|Average days from recorded acceptance to completion or now
numontimetasksforprocessmodel|Process|processModelId, includeSubProcessData|Counts open or completed tasks within deadline or without one
numoverduetasksforprocessmodel|Process|processModelId, includeSubProcessData|Counts late tasks including late completions
averagetaskcompletiontimeforprocessmodel|Process|Id, includeSubProcessData|Average days from assignment to completion or now
a!userRecordFilterList|Records|-|Offers Active and Inactive on a Boolean active field, with Active selected
a!latestHealthCheck|System|-|Runs the local administrator health report and returns findings under report
a!doesUserHaveAccess|People|fields|Checks whether all selected fields are readable
a!groupsByType|People|groupType, pagingInfo|Pages through groups of one type
torecord|Text|xml, type|Reads flat XML into a custom data type
todatasubset|Lists|arrayToPage, pagingConfiguration|Applies all sort keys before selecting a page
a!customFieldSum|Records|value|Adds numbers from the row
a!customFieldSubtract|Records|value1, value2|Subtracts the second number from the first
a!customFieldMultiply|Records|value|Multiplies numbers from the row
a!customFieldDivide|Records|numerator, denominator|Divides two numbers
a!customFieldConcat|Records|value|Joins values as text
a!customFieldCondition|Records|field, operator, value|Tests a field against a value
a!customFieldDateDiff|Records|startDate, endDate, interval|Counts whole elapsed days, hours, minutes or seconds
a!customFieldDefaultValue|Records|value, default|Uses the first nonempty fallback
a!customFieldMatch|Records|value, equals, whenTrue, then, default|Chooses the first matching result
a!customFieldLogicalExpression|Records|operator, conditions|Combines tests using AND or OR
userday|Dates|date|Day of the month in the user’s zone
usermonth|Dates|date|Month in the user’s zone
useryear|Dates|date|Year in the user’s zone
userweekday|Dates|date, return_type|Local weekday with Sunday or Monday first
userweeknum|Dates|date, methodology|Local week number with a chosen first weekday
userdayofyear|Dates|date|Local day number starting at one
userdaysinmonth|Dates|month, year|Number of days in a Gregorian month
usereomonth|Dates|starting_date, months|Last day of the shifted local month
useredate|Dates|start_date, months|Shifts the local date by whole months
userisleapyear|Dates|year|Checks a Gregorian year for a leap day
userlocale|Dates|user|Preferred language and region
isInDaylightSavingTime|Dates|date, timezone|Checks the daylight offset at an instant
a!startsWith|Text|text, startsWithText|Checks the beginning, including case
a!endsWith|Text|text, endsWithText|Checks the ending, including case
a!isInText|Text|text, subtext|Looks for a substring
a!leftb|Text|text, num_bytes, encoding|Takes whole characters from the first UTF-8 bytes
leftb|Text|text, num_bytes, encoding|Takes whole characters from the first UTF-8 bytes
a!rightb|Text|text, num_bytes, encoding|Takes whole characters from the last UTF-8 bytes
rightb|Text|text, num_bytes, encoding|Takes whole characters from the last UTF-8 bytes
a!midb|Text|text, start_num, num_bytes, encoding|Reads a range of UTF-8 bytes starting at one
midb|Text|text, start_num, num_bytes, encoding|Reads a range of UTF-8 bytes starting at one
a!replaceb|Text|old_text, start_num, num_chars, new_text, encoding|Replaces a range of UTF-8 bytes
replaceb|Text|old_text, start_num, num_chars, new_text, encoding|Replaces a range of UTF-8 bytes
a!swissFranc|Text|number, decimals, noApostrophes, showPrefixSymbol|Formats francs with optional CHF prefix
swissFranc|Text|number, decimals, noApostrophes, showPrefixSymbol|Formats francs with optional CHF prefix
urlwithparameters|Text|path, parameterNames, parameterValues|Adds encoded query parameters to a URL
append|Lists|array, value|Adds a value to the end of a list
index|Lists|data, index, default|Reads an item by position or a field by name, with a fallback when it isn’t there
insert|Lists|array, value, index|Adds a value at a position
remove|Lists|array, index|Removes the item at a position
length|Lists|array|How many items a list has
count|Lists|value|How many items are given
contains|Lists|array, value|True when a list has the value
where|Lists|booleanArray, default|Positions that are true
wherecontains|Lists|values, array|Positions in a list that hold any of the values
joinarray|Lists|array, separator|Joins a list into one text
ldrop|Lists|array, number|Drops items from the start
rdrop|Lists|array, number|Drops items from the end
reverse|Lists|array|Turns a list round
union|Lists|array1, array2|Everything in either list, without repeats
intersection|Lists|array1, array2|What both lists have
difference|Lists|array1, array2|What only the first list has
enumerate|Lists|number|The numbers from 0 up to one less than this
repeat|Lists|times, input|A list that repeats a value
a!flatten|Lists|array|Turns lists inside lists into one list
a!update|Lists|data, index, value|A copy of a list, map or record with one part changed
a!sortlist|Lists|list, sort|Sorts a list of maps
updatearray|Lists|array, index, value|A copy of a list with one item changed
a!forEach|Looping|items, expression|Runs the expression for each item. Use fv!item, fv!index, fv!isFirst, fv!isLast
reduce|Looping|function, initial, list|Combines a list into one value
filter|Looping|predicate, list|Keeps the items a rule is true for
reject|Looping|predicate, list|Drops the items a rule is true for
any|Looping|predicate, list|True when the rule is true for at least one item
all|Looping|predicate, list|True when the rule is true for every item
none|Looping|predicate, list|True when the rule is true for no item
merge|Looping|list1, list2|Pairs up lists, position by position
if|Logic|condition, valueIfTrue, valueIfFalse|Chooses one of two values
and|Logic|value1, value2|True when every value is true
or|Logic|value1, value2|True when any value is true
not|Logic|value|Swaps true and false
choose|Logic|key, choice1, choice2|Picks a choice by its number
a!match|Logic|value, equals, then, whenTrue, default|Compares a value with several cases and returns the first that fits
a!localVariables|Logic|local!name, expression|Names values once, then uses them in the last expression
a!refreshVariable|Logic|value, refreshAlways, refreshInterval, refreshOnVarChange, refreshAfter|Controls when a local variable is worked out again
a!defaultValue|Logic|value, default|The first value that isn’t empty
a!isNullOrEmpty|Logic|value|True for null, empty text and empty lists
a!isNotNullOrEmpty|Logic|value|True when there is something there
isnull|Logic|value|True when the value is null
error|Logic|message|Stops with a message
concat|Text|text1, text2|Joins texts
find|Text|searchText, withinText, startNumber|Position of one text inside another, matching case
search|Text|searchText, withinText, startNumber|Position of one text inside another, ignoring case
substitute|Text|withinText, searchText, replaceText|Replaces text everywhere it appears
replace|Text|oldText, startNumber, length, newText|Replaces text by position
left|Text|text, length|The first characters
right|Text|text, length|The last characters
mid|Text|text, startNumber, length|Characters from the middle
len|Text|text|How many characters
lower|Text|text|Lower case
upper|Text|text|Upper case
proper|Text|text|Capital letter on each word
trim|Text|text|Removes extra spaces
split|Text|text, separator|Cuts text into a list
extract|Text|text, startDelimiter, endDelimiter|The parts between two markers
exact|Text|text1, text2|True when texts match, including case
like|Text|text, pattern|Matches with * and ?
text|Text|value, format|Formats a number or date, such as "0.00" or "d mmm yyyy"
fixed|Text|number, decimals, noCommas|A number with a set number of decimals
dollar|Text|number, decimals, noCommas|A number shown in dollars
a!currency|Text|isoCode, value, decimals|A number shown in a currency
initials|Text|text|First letter of each word
padleft|Text|text, length|Adds spaces before
padright|Text|text, length|Adds spaces after
stripHtml|Text|html|Removes HTML tags
char|Text|number|A character from its number. char(10) starts a new line
today|Dates|-|Today’s date
now|Dates|-|The date and time now
date|Dates|year, month, day|Makes a date
datetime|Dates|year, month, day, hour, minute, second|Makes a date and time
day|Dates|date|Day of the month
month|Dates|date|Month number
year|Dates|date|Year
hour|Dates|time|Hour
minute|Dates|time|Minute
weekday|Dates|date|Day of the week. Sunday is 1
weeknum|Dates|date|Week of the year
daysinmonth|Dates|month, year|How many days a month has
edate|Dates|date, months|The same day some months later
eomonth|Dates|date, months|Last day of the month, some months later
calisworkday|Dates|datetime, calendar_name|Does the calendar include this date?
calisworktime|Dates|datetime, calendar_name|Is the calendar open at this time?
caladddays|Dates|start_datetime, number, calendar_name|Move by working days
caladdhours|Dates|start_datetime, number, calendar_name|Move by working hours
calworkdays|Dates|start_datetime, end_datetime, calendar_name|Count working dates including both ends
calworkhours|Dates|start_datetime, end_datetime, calendar_name|Count whole working hours
workday|Dates|date, days, holidays|The date some working days later
networkdays|Dates|startDate, endDate, holidays|Working days between two dates
a!addDateTime|Dates|startDateTime, years, months, days, hours, minutes, seconds|Adds time to a date and time
a!subtractDateTime|Dates|startDateTime, years, months, days, hours, minutes, seconds|Takes time off a date and time
toboolean|Conversion|value|To true or false
todate|Conversion|value|To a date
todatetime|Conversion|value|To a date and time
todecimal|Conversion|value|To a decimal number
tointeger|Conversion|value|To a whole number
tostring|Conversion|value|To one text
touniformstring|Conversion|value|To a list of texts
touser|Conversion|username|To a person
togroup|Conversion|value|To a group
displayvalue|Conversion|value, inputArray, replaceArray, default|Swaps codes for the words that match them
a!toJson|Conversion|value|To JSON text
a!fromJson|Conversion|jsonText|Reads JSON text
abs|Numbers|number|Drops the minus sign
round|Numbers|number, decimals|Rounds
rounddown|Numbers|number, decimals|Rounds towards zero
roundup|Numbers|number, decimals|Rounds away from zero
ceiling|Numbers|number|Up to the next whole number
floor|Numbers|number|Down to a whole number
mod|Numbers|dividend, divisor|What is left after dividing
sum|Numbers|number1, number2|Adds
average|Numbers|number1, number2|The mean
max|Numbers|number1, number2|The largest
min|Numbers|number1, number2|The smallest
product|Numbers|number1, number2|Multiplies
power|Numbers|base, exponent|Raises to a power
sqrt|Numbers|number|Square root
rand|Numbers|count|Random numbers from 0 to 1
a!map|Data|name: value|Makes a map of named values
a!keys|Data|map|The names in a map
a!urlForSite|Links|sitePage, urlParameters|Address of a site page, e.g. 'site!My Site.pages.home'
a!urlForPortal|Links|portalPage, urlParameters, locale|Address of a public portal page
a!urlForRecord|Links|recordType, targetLocation, identifier, view|Record addresses for a site page or "TEMPO"
readexcelcellbyname|Data|excelDocument, cellName, sheetNumber|Read a formatted named cell or address. Pass true as positional argument 4 for raw values
readexcelsheet|Data|excelDocument, sheetNumber, startRow, numberOfColumns, password, stopReadingAtFirstBlankRow|Read .xlsx rows into .result. Sheet and row numbers start at zero. Use .values for formatted cells. Pass true as positional argument 7 for raw values
readexcelsheetpaging|Data|excelDocument, sheetNumber, pagingInfo, numberOfColumns, password, stopReadingAtFirstBlankRow|Read an .xlsx page into .data. Sheet numbers start at zero and paging starts at one. Pass true as positional argument 7 for raw values
a!queryRecordType|Data|recordType, fields, filters, pagingInfo, fetchTotalCount, relatedRecordData|Reads records. The rows are in .data
a!eventHistoryList|Interface|recordType, identifier, label, labelPosition, instructions, showWhen|Shows events for a readable record, newest first. Load more events continues in pages of 100 by default
a!recordData|Data|recordType, filters, relatedRecordData|Records for a grid or chart
a!queryFilter|Data|field, operator, value, applyWhen|One condition, such as field = value
a!queryLogicalExpression|Data|operator, filters, logicalExpressions, ignoreFiltersWithEmptyValues|Combines conditions with AND or OR
a!pagingInfo|Data|startIndex, batchSize, sort|Which rows to return
a!sortInfo|Data|field, ascending|What to sort by
a!aggregationFields|Data|groupings, measures|Groups and totals records
a!grouping|Data|field, alias, interval|Groups by a field
a!measure|Data|function, field, filters, alias|COUNT, SUM, AVG, MIN or MAX
a!save|Saving|target, value|Saves a value into a variable. Use save!value for what was entered
a!writeRecords|Saving|records, onSuccess, onError|Creates or updates records
a!deleteRecords|Saving|records, onSuccess, onError|Deletes records
a!startProcess|Saving|processModel, processParameters, onSuccess, onError|Starts a process
a!cancelProcess|Saving|processId, onSuccess, onError|Cancels a running process
a!completeTask|Saving|taskId, taskInputs, onSuccess, onError|Completes a task assigned to this person
a!createFolder|Saving|name, parentFolder, onSuccess, onError|Creates a folder for documents
a!createKnowledgeCenter|Saving|name, onSuccess, onError|Creates a top folder for documents
a!deleteKnowledgeCenter|Saving|knowledgeCenter, deleteSubfolders, onSuccess, onError|Deletes a top folder
a!editKnowledgeCenterProperties|Saving|knowledgeCenter, name, onSuccess, onError|Renames a top folder
a!moveFolder|Saving|folder, destinationFolder, destinationKC, onSuccess, onError|Moves a folder and what's in it
a!editFolderProperties|Saving|folder, name, onSuccess, onError|Renames a folder
a!lockDocument|Saving|document, onSuccess, onError|Stops other people replacing a document
a!unlockDocument|Saving|document, onSuccess, onError|Lets others replace it again
a!createUser|Saving|username, firstName, lastName, email, onSuccess, onError|Creates an account, in a process
a!deactivateUser|Saving|user, onSuccess, onError|Turns an account off, in a process
a!reactivateUser|Saving|user, onSuccess, onError|Turns an account back on, in a process
a!updateUserProfile|Saving|user, firstName, lastName, email, supervisor, timeZone, onSuccess, onError|Changes an account, in a process
a!updateUserType|Saving|user, newUserType, onSuccess, onError|Makes someone an administrator, in a process
a!createGroup|Saving|name, description, parent, onSuccess, onError|Creates a group, in a process
a!editGroup|Saving|group, name, description, onSuccess, onError|Changes an application group's name or description in a process
a!deleteGroup|Saving|group, onSuccess, onError|Deletes an unused application group in a process
a!addAdminsToGroup|Saving|group, newAdministrators, onSuccess, onError|Adds users or groups as group administrators in a process
a!removeGroupAdmins|Saving|group, administratorsToRemove, onSuccess, onError|Removes group administrators in a process
a!exportProcessReportToExcel|Saving|report, filters, context, documentName, saveInFolder, includeHeader, onSuccess, onError|Exports visible report columns to a new workbook in fv!newDocument
a!exportProcessReportToCsv|Saving|report, filters, context, documentName, saveInFolder, includeHeader, onSuccess, onError|Exports visible report columns to a new CSV in fv!newDocument
a!writeToMultipleDataStoreEntities|Saving|valuesToStore, onSuccess, onError|Writes a list of a!entityData values in one store and returns fv!storedValues
a!removeGroupMembers|Saving|group, members, onSuccess, onError|Takes people out of a group, in a process
a!setGroupAttributes|Saving|group, attributes, onSuccess, onError|Sets a group's attributes, in a process
a!moveDocument|Saving|document, destination, onSuccess, onError|Moves uploaded documents to a folder
a!editDocumentProperties|Saving|document, name, description, onSuccess, onError|Renames or describes an uploaded document
a!deleteDocument|Saving|document, onSuccess, onError|Deletes uploaded documents
a!deleteFolder|Saving|folder, onSuccess, onError|Deletes an empty folder made while running
loggedInUser|People|-|Whoever is signed in
user|People|username, property|A detail about someone, such as "firstName" or "email"
group|People|groupId, property|A detail about a group
a!isUserMemberOfGroup|People|username, groups|True when someone is in any of the groups
a!httpResponse|Web APIs|statusCode, headers, body|What a Web API sends back
a!httpHeader|Web APIs|name, value|One response header`;
export const DOCS = new Map(T.trim().split('\n').map(l => { const [name, group, inputs, text] = l.split('|'); return [name.toLowerCase(), { name, group, inputs: inputs === '-' ? [] : inputs.split(', '), text }]; }));

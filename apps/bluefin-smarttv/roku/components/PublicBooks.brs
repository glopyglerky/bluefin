' Complete public resources, resolved and verified by the canonical Rust service.
' Native text uses every character; images use only the verified complete bytes.
sub publicReadBook(item as Object)
    if not publicCurrent(item) or item.hasChildren then return
    action = "read"
    if item.kind = "image" then action = "download"
    if not pHas(["book","image"],item.kind) or not pHas(item.permittedActions,action) then return
    extra = {itemId:item.id,action:action}
    if item.catalogCursor <> invalid then extra.cursor = item.catalogCursor
    m.status.text = "Loading the complete resource..."
    publicRequest("resource",pInput(m.publicPrefs,item.sourceId,"Resource",extra),{item:item})
end sub

sub publicShowBook(value as Object)
    ' PublicTask verified complete bytes, SHA256, exact selection and native DTO.
    if not publicCurrent(value.item) then return
    publicCloseBook(false)
    if value.mimeType = "application/pdf"
        publicNotice(value.item)
        m.status.text = "This complete PDF needs a PDF reader. Its original source page is shown; Roku has no built-in PDF renderer."
        return
    end if
    if value.mimeType = "image/png" or value.mimeType = "image/jpeg"
        data = CreateObject("roByteArray")
        data.FromBase64String(value.base64)
        suffix = ".png"
        if value.mimeType = "image/jpeg" then suffix = ".jpg"
        path = "tmp:/bluefin-resource-" + value.contentSha256 + suffix
        if not data.WriteFile(path)
            m.status.text = "The TV could not prepare the verified image."
            return
        end if
        m.publicBook = {item:value.item,imagePath:path,account:m.accountGeneration,revision:m.publicRevision}
        m.top.findNode("bookTitle").text = value.item.title
        m.top.findNode("bookCredit").text = value.item.attribution
        m.top.findNode("resourceImage").uri = path
        m.top.findNode("resourceImage").visible = true
        m.top.findNode("bookText").visible = false
        m.top.findNode("bookPosition").text = "Complete image - Back: close - Options: sources"
        m.top.findNode("bookReader").visible = true
        m.top.findNode("bookReader").SetFocus(true)
        return
    end if
    m.top.findNode("resourceImage").visible = false
    m.top.findNode("bookText").visible = true
    m.publicBook = {item:value.item,text:value.text,page:0,account:m.accountGeneration,revision:m.publicRevision}
    m.top.findNode("bookTitle").text = value.item.title
    m.top.findNode("bookCredit").text = value.item.attribution
    m.top.findNode("bookReader").visible = true
    publicBookPage()
end sub

sub publicCloseBook(showDetail as Boolean)
    if m.publicBook = invalid then return
    item = m.publicBook.item
    if m.publicBook.imagePath <> invalid then DeleteFile(m.publicBook.imagePath)
    m.top.findNode("resourceImage").uri = ""
    m.top.findNode("resourceImage").visible = false
    m.publicBook = invalid
    m.top.findNode("bookText").text = ""
    m.top.findNode("bookTitle").text = ""
    m.top.findNode("bookCredit").text = ""
    m.top.findNode("bookPosition").text = ""
    m.top.findNode("bookReader").visible = false
    if showDetail and publicCurrent(item) then publicItem(item)
    m.list.SetFocus(true)
end sub

sub publicBookPage()
    book = m.publicBook
    if book = invalid then return
    if book.account <> m.accountGeneration or book.revision <> m.publicRevision or not publicCurrent(book.item)
        publicCloseBook(false)
        return
    end if
    if book.imagePath <> invalid then return
    count = Int((book.text.Len() + 15999) / 16000)
    if book.page < 0 then book.page = 0
    if book.page >= count then book.page = count - 1
    pane = m.top.findNode("bookText")
    pane.text = book.text.Mid(book.page * 16000,16000)
    m.top.findNode("bookPosition").text = "Section " + (book.page+1).ToStr() + " of " + count.ToStr() + " - Up/Down: scroll - Left/Right: section - Back: close - Options: sources"
    pane.SetFocus(true)
end sub

function publicBookKey(key as String) as Boolean
    book = m.publicBook
    if book = invalid then return false
    if book.account <> m.accountGeneration or book.revision <> m.publicRevision or not publicCurrent(book.item)
        publicCloseBook(false)
        return true
    end if
    if key = "back"
        publicCloseBook(true)
        return true
    else if key = "options"
        publicCloseBook(false)
        publicSourceSettings()
        return true
    else if book.imagePath <> invalid
        return false
    else if key = "left" or key = "replay"
        book.page = book.page - 1
        publicBookPage()
        return true
    else if key = "right" or key = "fastforward"
        book.page = book.page + 1
        publicBookPage()
        return true
    end if
    return false
end function

sub publicBookAppearance(background as String, textColor as String)
    m.top.findNode("bookBackground").color = background
    for each id in ["bookTitle","bookCredit","bookText","bookPosition"]
        m.top.findNode(id).color = textColor
    end for
end sub

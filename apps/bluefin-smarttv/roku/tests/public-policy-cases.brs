' Invoke RunPublicPolicyCases() with source/public-policy.brs in a Roku test scene.
' These cases call the shipped policy. They perform no HTTP or player operations.
function RunPublicPolicyCases() as Object
    result = {passed:0,failures:[]}
    prefs = pDefaults()
    prefs.country = "US"
    pTestCheck(result,prefs.directoryCountry = "unselected","rights country does not select a broadcaster country")
    prefs.Delete("directoryCountry")
    pTestCheck(result,pPreferences(prefs) and prefs.directoryCountry = "unselected","older preferences migrate independently")
    prefs.directoryCountry = "FR"
    pTestCheck(result,pPreferences(prefs) and prefs.country = "US","independent broadcaster choice preserves media rights")
    prefs.directoryCountry = "USA"
    pTestCheck(result,not pPreferences(prefs),"invalid broadcaster country fails validation")

    window = pCatalogWindow()
    cursor = invalid
    for index = 0 to 5
        nextCursor = "old-"+(index+1).ToStr()
        count = 20
        if index = 5
            nextCursor = invalid
            count = 7
        end if
        pTestCheck(result,pCatalogAdd(window,cursor,pTestPage(count,nextCursor)) = "","admit original page "+index.ToStr())
        cursor = nextCursor
    end for
    pTestCheck(result,window.pages.Count() = 4 and window.frontier = 107 and window.terminal = 107,"four pages retain discovered terminal")
    pTestCheck(result,pCatalogAdd(window,invalid,pTestPage(20,"renewed-1")) = "","renew first page continuation")
    pTestCheck(result,window.frontier = 107 and window.terminal = 107 and window.known[5].count = 7,"renewal preserves counts and terminal")
    pTestCheck(result,pCatalogPoint(window,"old-1") = invalid and pCatalogPoint(window,"old-2") = invalid,"retired chain cannot be requested")
    request = pCatalogRequestPoint(window,5)
    pTestCheck(result,request.index = 1 and request.cursor = "renewed-1","backfill resumes from nearest fresh predecessor")
    pTestCheck(result,pCatalogAdd(window,"renewed-1",pTestPage(20,"renewed-2")) = "","hydrate successor without truncating rows")
    request = pCatalogRequestPoint(window,5)
    pTestCheck(result,request.index = 2 and request.cursor = "renewed-2","next recovery hop uses renewed token")
    before = FormatJson(window)
    pTestCheck(result,pCatalogAdd(window,"renewed-2",pTestPage(19,"renewed-3")) <> "","changed row count requires refresh")
    pTestCheck(result,FormatJson(window) = before,"failed geometry preserves all prior evidence")
    pTestCheck(result,pCatalogAdd(window,"renewed-2",pTestPage(20,"renewed-1")) <> "","cursor cycle is rejected")

    empty = pCatalogWindow()
    cursor = invalid
    for index = 0 to 4
        nextCursor = "empty-"+(index+1).ToStr()
        pTestCheck(result,pCatalogAdd(empty,cursor,pTestPage(0,nextCursor)) = "","admit bounded empty page "+index.ToStr())
        pTestCheck(result,pCatalogContinuation(empty,index,index,0) = index+1,"empty traversal uses its immediate successor")
        cursor = nextCursor
    end for
    retry = pCatalogRequestPoint(empty,5)
    pTestCheck(result,retry.cursor = "empty-5","explicit continue after five empty pages reaches the unconsumed cursor")
    retryAgain = pCatalogRequestPoint(empty,5)
    pTestCheck(result,retryAgain.cursor = retry.cursor,"a failed attempt retains the exact retry cursor")
    pTestCheck(result,pCatalogAdd(empty,retry.cursor,pTestPage(2,invalid)) = "","later nonempty page remains reachable")
    pTestCheck(result,pCatalogAdd(empty,"empty-1",pTestPage(0,"empty-2")) = "","reload earlier empty page with a later resident range")
    pTestCheck(result,pCatalogContinuation(empty,1,1,0) = 2,"earlier empty backfill never jumps to the last resident page")

    png = CreateObject("roByteArray")
    png.FromHexString("89504e470d0a1a0a0000000d494844520000000100000001080200000000000000")
    pTestCheck(result,pResourceImageBounds(png,"image/png"),"bounded PNG dimensions")
    png[16] = 1
    pTestCheck(result,not pResourceImageBounds(png,"image/png"),"oversized PNG rejected before decode")
    jpeg = CreateObject("roByteArray")
    jpeg.FromHexString("ffd8ffc00008080001000101ffd9")
    pTestCheck(result,pResourceImageBounds(jpeg,"image/jpeg"),"bounded JPEG frame dimensions")
    jpeg[7] = 255
    pTestCheck(result,not pResourceImageBounds(jpeg,"image/jpeg"),"oversized JPEG rejected before decode")
    jpeg.FromHexString("ffd8ffe00020ffd9")
    pTestCheck(result,not pResourceImageBounds(jpeg,"image/jpeg"),"truncated JPEG segment rejected")
    jpeg.FromHexString("ffd8ffda0008ffd9")
    pTestCheck(result,not pResourceImageBounds(jpeg,"image/jpeg"),"JPEG without dimensions rejected")
    return result
end function
function pTestPage(count as Integer, nextCursor as Dynamic) as Object
    values = []
    for index = 0 to count-1
        values.Push({id:index.ToStr()})
    end for
    return {items:values,nextCursor:nextCursor}
end function
sub pTestCheck(result as Object, condition as Boolean, label as String)
    if condition then result.passed = result.passed+1 else result.failures.Push(label)
end sub

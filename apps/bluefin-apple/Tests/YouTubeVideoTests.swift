import XCTest
#if os(tvOS)
@testable import BluefinTV
#else
@testable import Bluefin
#endif

final class YouTubeVideoTests: XCTestCase {
    func testOnlyVideoDestinationsOfferTheOfficialPlayer() {
        for raw in ["https://www.youtube.com/watch?v=abcdefghijk", "https://youtu.be/abcdefghijk?t=62",
                    "https://m.youtube.com/shorts/abcdefghijk", "https://www.youtube.com/live/abcdefghijk",
                    "https://www.youtube.com/embed/abcdefghijk/"] {
            XCTAssertTrue(YouTubeVideoButton.supports(url: URL(string: raw)!), raw)
        }
        for raw in ["https://music.youtube.com/watch?v=abcdefghijk", "https://tv.youtube.com/",
                    "https://youtu.be.evil.test/abcdefghijk", "https://user@youtu.be/abcdefghijk",
                    "https://youtu.be:443/abcdefghijk", "https://youtu.be/%61bcdefghijk",
                    "https://youtu.be/abcdefghijk#fragment", "https://youtu.be/abcdefghijk/extra",
                    "https://www.youtube.com/watch?v=abcdefghijk&v=lmnopqrstuv",
                    "https://youtu.be/abcdefghijk?t=1&start=2", "https://www.youtube.com/playlist?list=abcdefghijk"] {
            XCTAssertFalse(YouTubeVideoButton.supports(url: URL(string: raw)!), raw)
        }
    }
}

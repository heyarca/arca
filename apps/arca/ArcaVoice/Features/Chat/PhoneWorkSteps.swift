import Foundation
import ArcaVoiceKit

/// The tool steps a finished Mac chat turn ran, as the paired Mac reports them: a step type and
/// one short line each, capped at 30 (`count` is the real total). Read-only on the phone.
struct PhoneWorkSteps: Codable, Equatable {
    struct Step: Codable, Equatable {
        let type: String
        let detail: String

        /// "명령 실행 pnpm test" / "Ran command pnpm test". Unknown step types keep their detail only.
        var line: String {
            let label: String? = switch type {
            case "command_execution": L("명령 실행", "Ran command")
            case "file_change": L("파일 수정", "Edited file")
            case "file_search": L("파일 검색", "Searched files")
            case "web_search": L("웹 검색", "Searched web")
            case "dynamic_tool": L("도구 실행", "Used tool")
            case "subagent": L("하위 작업", "Sub-agent")
            case "todo_list": L("할 일 정리", "Updated to-dos")
            default: nil
            }
            return [label, detail.isEmpty ? nil : detail].compactMap { $0 }.joined(separator: " ")
        }
    }

    let count: Int
    let steps: [Step]

    /// "작업 3단계" / "3 steps", following the app language.
    var title: String { L("작업 \(count)단계", count == 1 ? "1 step" : "\(count) steps") }

    /// Steps the Mac did not list because of the cap.
    var hidden: Int { max(0, count - steps.count) }
    var hiddenLabel: String? { hidden > 0 ? L("외 \(hidden)개", "+\(hidden) more") : nil }
}

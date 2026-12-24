public class CaseNull {
    public static void main(String[] args) {
        String s = "a";
        switch (s) {
            case null: // error: NJP1001
                break;
            default:
        }
    }
}

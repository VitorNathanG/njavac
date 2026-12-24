public class CasePattern {
    public static void main(String[] args) {
        Object o = args;
        switch (o) {
            case String s: // error: NJP1001
                break;
            default:
        }
    }
}

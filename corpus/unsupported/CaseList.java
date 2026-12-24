public class CaseList {
    public static void main(String[] args) {
        switch (args.length) {
            case 0, 1: // error: NJP1001
                break;
        }
    }
}

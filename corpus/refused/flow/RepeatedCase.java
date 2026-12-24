public class RepeatedCase {
    public static void main(String[] args) {
        switch (args.length) {
            case 1:
            case 1: // error: NJS0001
        }
    }
}

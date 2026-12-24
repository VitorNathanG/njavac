public class UnknownLabel {
    public static void main(String[] args) {
        while (args.length == 0) {
            break outer; // error: NJS0001
        }
    }
}

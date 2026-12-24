public class RepeatedDefault {
    public static void main(String[] args) {
        switch (args.length) {
            default:
            default: // error: NJS0001
        }
    }
}

public class LocalForwardReference {
    public static void main(String[] args) {
        interface Local {
            int VALUE = VALUE + 1; // error: NJS0001
        }
        System.out.println(Local.VALUE);
    }
}

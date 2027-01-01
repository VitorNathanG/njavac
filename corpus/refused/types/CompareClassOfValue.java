public class CompareClassOfValue {
    public static void main(String[] args) {
        Integer number = 1;
        System.out.println(number.getClass() == String.class); // error: NJS0001
    }
}

import java.util.List;

public class CreateGenericArray {
    public static void main(String[] args) {
        List<String>[] lists = new List<String>[1]; // error: NJS0001
    }
}

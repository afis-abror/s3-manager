import { ApiError, api } from "@/lib/api";
import { EstablishInput, EstablishResult } from "@s3m/shared";
import { useMutation } from "@tanstack/react-query";

const useEstablishConnection = () =>
   useMutation<EstablishResult, ApiError, EstablishInput>({
      mutationFn: (body) =>
         api.post<EstablishResult>("/api/servers/establish", body),
   });

export default useEstablishConnection;
